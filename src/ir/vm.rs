use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use crate::diag::{Span, StackFrame};
use crate::eval::call::{self, ResolvedCallArgs};
use crate::eval::enumeration;
use crate::eval::stability::StabilityMode;
use crate::eval::{sets, Completion, Evaluator, Signal};
use crate::ir::types::{
    BlockId, GuardOp, Instance, InstanceId, IrPredicate, IrResultClause, Op, Terminator, ValId,
};
use crate::ir::IrStore;
use crate::model::set::DerefSet;
use crate::model::{
    same, same_nature, ComposedSet, Computation, DependentResult, EnumDef, EnumValue,
    EnumeratedSet, LabelSet, Nature, ParamSpace, PredicateSet, RangeKind, RangeSet, Record,
    ResultConstraint, SameKey, Shape, Signature, StructDef, TupleShape, Value,
};
use crate::syntax::ast::{self, BinaryOp, UnaryOp};

/// Runtime execution counters for measuring IR VM behavior and refinement impact.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct VmStats {
    pub blocks_visited: usize,
    pub insts_executed: usize,
    pub guards_executed: usize,
    pub direct_calls: usize,
    pub dynamic_calls: usize,
    pub native_calls: usize,
}

/// Borrowed or shared handle to an [`IrStore`] for [`IrVm`].
pub enum IrStoreRef<'a> {
    Borrowed(&'a IrStore),
    Shared(Rc<RefCell<IrStore>>),
}

impl<'a> IrStoreRef<'a> {
    fn instance_rc(&self, id: InstanceId) -> Rc<Instance> {
        match self {
            IrStoreRef::Borrowed(s) => s.instance_rc(id),
            IrStoreRef::Shared(rc) => rc.borrow().instance_rc(id),
        }
    }

    fn default_instance_for_origin(&self, origin: crate::syntax::OriginId) -> Option<InstanceId> {
        match self {
            IrStoreRef::Borrowed(s) => {
                let tid = s.template_for_origin(origin)?;
                s.instances_of(tid).first().copied()
            }
            IrStoreRef::Shared(_) => None,
        }
    }
}

/// Slot-based IR VM executing materialized [`InstanceId`]s over dense `Vec<Value>` register files.
pub struct IrVm<'a> {
    pub store: IrStoreRef<'a>,
    pub eval: &'a mut Evaluator,
    pub stats: VmStats,
    pub call_depth: usize,
}

impl<'a> IrVm<'a> {
    pub fn new(store: &'a IrStore, eval: &'a mut Evaluator) -> Self {
        Self {
            store: IrStoreRef::Borrowed(store),
            eval,
            stats: VmStats::default(),
            call_depth: 0,
        }
    }

    /// Creates an `IrVm` backed by `eval.ir_store` (allowing re-entrant lowering & calls).
    pub fn for_evaluator(eval: &'a mut Evaluator) -> Self {
        let store = eval.ir_store.clone();
        Self {
            store: IrStoreRef::Shared(store),
            eval,
            stats: VmStats::default(),
            call_depth: 0,
        }
    }

    /// Executes `instance_id` with `captures` and `args` matching block 0's parameters.
    pub fn exec_instance(
        &mut self,
        instance_id: InstanceId,
        captures: &[Value],
        args: &[Value],
    ) -> Result<Completion, Signal> {
        if self.call_depth >= self.eval.config.max_call_depth {
            return Err(self.eval.trap_error(
                format!(
                    "IR VM maximum call depth ({}) exceeded",
                    self.eval.config.max_call_depth
                ),
                None,
            ));
        }
        self.call_depth += 1;
        let base_stab_depth = self.eval.stability.depth();
        let res = self.exec_frame(instance_id, captures, args);
        if res.is_err() {
            self.eval.stability.truncate(base_stab_depth);
        } else {
            while self.eval.stability.depth() > base_stab_depth {
                let frame = self.eval.stability.pop();
                self.eval.stability.merge_absences(frame.open_absences);
            }
        }
        self.call_depth -= 1;
        res
    }

    fn merge_lexical_finals(&self, local_finals: &[String]) -> Rc<BTreeSet<String>> {
        let mut finals = (*self.eval.env.lexical_finals()).clone();
        for f in local_finals {
            finals.insert(f.clone());
        }
        Rc::new(finals)
    }

    fn verify_belongs_range_call(
        &mut self,
        recv_val: &Value,
        call_args: &ResolvedCallArgs,
        comp: &Completion,
        span: Option<Span>,
    ) -> Result<(), Signal> {
        let (Value::StructValue(sv), Completion::Value(br_val)) = (recv_val, comp) else {
            return Ok(());
        };
        if !sv.members.contains_key("belongs") || !sv.members.contains_key("belongs_range") {
            return Ok(());
        }
        let Some(b_fn) = sv.members.get("belongs") else {
            return Ok(());
        };
        let (self_arg, cands_arg): (&Value, &Value) = match call_args {
            ResolvedCallArgs::Named(arg_map) => {
                match (arg_map.get("self"), arg_map.get("candidates")) {
                    (Some(s), Some(c)) => (s, c),
                    _ => return Ok(()),
                }
            }
            ResolvedCallArgs::Positional { unnamed, named } => {
                let s = named.get("self").or_else(|| unnamed.first());
                let c = named.get("candidates").or_else(|| {
                    if named.contains_key("self") {
                        unnamed.first()
                    } else {
                        unnamed.get(1)
                    }
                });
                match (s, c) {
                    (Some(s), Some(c)) => (s, c),
                    _ => return Ok(()),
                }
            }
            ResolvedCallArgs::Empty => return Ok(()),
        };
        if sets::is_set(self.eval, self_arg) {
            let br = sets::BelongsRange::from_value(self.eval, br_val, span)?;
            sets::verify_belongs_range_obligation(
                self.eval,
                self_arg,
                cands_arg,
                br,
                b_fn,
                span,
            )?;
        }
        Ok(())
    }

    fn exec_frame(
        &mut self,
        instance_id: InstanceId,
        captures: &[Value],
        args: &[Value],
    ) -> Result<Completion, Signal> {
        let inst = self.store.instance_rc(instance_id);
        let mut regs = vec![Value::Bool(false); inst.next_val as usize];
        let mut is_no_value = vec![false; inst.next_val as usize];

        // Populate entry block parameters: [captures..., args...]
        // If `captures` is empty and the instance has constant singleton capture constraints
        // (produced by devirtualization), materialize them automatically.
        let entry_params = &inst.blocks[0].params;
        let auto_caps: Vec<Value> = if captures.is_empty() && !inst.capture_names.is_empty() {
            inst.key
                .capture_constraints
                .iter()
                .filter_map(|c| match c {
                    Value::EnumeratedSet(es) if es.0.len() == 1 => Some(es.0[0].clone()),
                    _ => None,
                })
                .collect()
        } else {
            Vec::new()
        };
        let eff_caps: &[Value] = if !auto_caps.is_empty() {
            &auto_caps
        } else {
            captures
        };
        if entry_params.len() != eff_caps.len() + args.len() {
            return Err(self.eval.trap_error(
                format!(
                    "IR frame entry arity mismatch for `{}`: expected {} ({}+{}), got {}+{}",
                    inst.name,
                    entry_params.len(),
                    inst.capture_names.len(),
                    inst.param_names.len(),
                    eff_caps.len(),
                    args.len()
                ),
                None,
            ));
        }
        for (p, v) in entry_params.iter().zip(eff_caps.iter().chain(args.iter())) {
            regs[p.val.0 as usize] = v.clone();
        }

        let mut cur_bb = BlockId(0);
        // Reusable scratch buffer for parallel block-parameter copies on edges.
        let mut edge_vals: Vec<(Value, bool)> = Vec::new();
        // Per-`for`-loop seen sets for duplicate detection in `for (x ∈ source)`.
        let mut enum_seen: HashMap<ValId, Option<HashSet<SameKey>>> = HashMap::new();

        loop {
            self.stats.blocks_visited += 1;
            let bb = &inst.blocks[cur_bb.0 as usize];

            for instruction in &bb.insts {
                self.stats.insts_executed += 1;
                let span = instruction.span;
                match &instruction.op {
                    Op::Const(v) => {
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = v.clone();
                            is_no_value[res.0 as usize] = false;
                        }
                    }

                    Op::NoValue => {
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Bool(false);
                            is_no_value[res.0 as usize] = true;
                        }
                    }

                    Op::LoadGlobal(name) => {
                        let b = self.eval.env.get(name).ok_or_else(|| {
                            self.eval
                                .trap_error(format!("undefined binding `{name}`"), span)
                        })?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = b.value.clone();
                        }
                    }

                    Op::DefineGlobal {
                        name,
                        value,
                        constraint,
                        is_mut,
                        is_final,
                        is_pub,
                    } => {
                        let val = regs[value.0 as usize].clone();
                        let final_constraint = match constraint {
                            Some(cv) => regs[cv.0 as usize].clone(),
                            None => Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![val.clone()]))),
                        };
                        let binding = crate::eval::env::Binding {
                            value: val,
                            constraint: final_constraint,
                            is_mut: *is_mut,
                            is_final: *is_final,
                            is_pub: *is_pub,
                        };
                        self.eval.env.declare(
                            name.clone(),
                            binding,
                            self.eval.modules.is_boot_site(span),
                            span,
                        )?;
                    }

                    Op::StoreGlobal { name, value } => {
                        let new_val = regs[value.0 as usize].clone();
                        let (is_mut, declared_c) = {
                            let b = self.eval.env.get(name).ok_or_else(|| {
                                self.eval
                                    .trap_error(format!("undefined binding `{name}`"), span)
                            })?;
                            (b.is_mut, b.constraint.clone())
                        };
                        if !is_mut {
                            return Err(self.eval.trap_error(
                                format!("cannot assign to immutable binding `{name}`"),
                                span,
                            ));
                        }
                        let is_transient =
                            self.eval.stability.mode() == StabilityMode::TransientPredicate;
                        if !is_transient {
                            self.eval.stability.push(StabilityMode::Strict);
                        }
                        let ok = sets::validate_belonging(self.eval, &new_val, &declared_c, span);
                        if !is_transient {
                            let stab = self.eval.stability.finish_strict(span);
                            if !ok? {
                                return Err(self.eval.trap_error(
                                    format!(
                                        "value {new_val} does not belong to constraint {declared_c} in assignment to `{name}`"
                                    ),
                                    span,
                                ));
                            }
                            stab?;
                        } else if !ok? {
                            return Err(self.eval.trap_error(
                                format!(
                                    "value {new_val} does not belong to constraint {declared_c} in assignment to `{name}`"
                                ),
                                span,
                            ));
                        }
                        self.eval.env.update_mut_value(name, new_val, span)?;
                    }

                    Op::Copy(src) => {
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = regs[src.0 as usize].clone();
                            is_no_value[res.0 as usize] = is_no_value[src.0 as usize];
                        }
                    }

                    Op::Binary { op, left, right } => {
                        let out = self.exec_binary(
                            *op,
                            &regs[left.0 as usize],
                            &regs[right.0 as usize],
                            span,
                        )?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = out;
                        }
                    }

                    Op::Unary { op, operand } => {
                        let out = self.exec_unary(*op, &regs[operand.0 as usize], span)?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = out;
                        }
                    }

                    Op::GetField { obj, field } => {
                        let out = self.exec_get_field(&regs[obj.0 as usize], field, span)?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = out;
                        }
                    }

                    Op::Index { base, index } => {
                        let out =
                            self.exec_index(&regs[base.0 as usize], &regs[index.0 as usize], span)?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = out;
                        }
                    }

                    Op::MakeRecord(fields) => {
                        let mut map = BTreeMap::new();
                        for (k, v) in fields {
                            if map.insert(k.clone(), regs[v.0 as usize].clone()).is_some() {
                                return Err(self.eval.trap_error(
                                    format!("duplicate field `{k}` in record literal"),
                                    span,
                                ));
                            }
                        }
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Record(Rc::new(Record(map)));
                        }
                    }

                    Op::UpdateRecord { base, overrides } => {
                        let base_val = &regs[base.0 as usize];
                        let mut map = match base_val {
                            Value::Record(r) => r.0.clone(),
                            Value::StructValue(sv) => sv.members.clone(),
                            other => {
                                return Err(self.eval.trap_error(
                                    format!(
                                        "record update requires record or struct value, got {}",
                                        other.nature()
                                    ),
                                    span,
                                ));
                            }
                        };
                        let mut seen = BTreeSet::new();
                        for (k, v) in overrides {
                            if !seen.insert(k.clone()) {
                                return Err(self.eval.trap_error(
                                    format!("duplicate field `{k}` in record update"),
                                    span,
                                ));
                            }
                            map.insert(k.clone(), regs[v.0 as usize].clone());
                        }
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Record(Rc::new(Record(map)));
                        }
                    }

                    Op::SetField { base, field, value } => {
                        let base_val = &regs[base.0 as usize];
                        let new_val = regs[value.0 as usize].clone();
                        let rebuilt = match base_val {
                            Value::Record(rec) => {
                                let mut map = rec.0.clone();
                                map.insert(field.clone(), new_val);
                                Value::Record(Rc::new(Record(map)))
                            }
                            Value::StructValue(sv) => {
                                let mut members = sv.members.clone();
                                members.insert(field.clone(), new_val);
                                let new_sv = call::construct_struct_from_fields(
                                    self.eval,
                                    &sv.def,
                                    &members,
                                    span,
                                )?;
                                Value::StructValue(new_sv)
                            }
                            other => {
                                return Err(self.eval.trap_error(
                                    format!(
                                        "cannot assign member `.{field}` on value of nature {}",
                                        other.nature()
                                    ),
                                    span,
                                ));
                            }
                        };
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = rebuilt;
                        }
                    }

                    Op::SetIndex { base, index, value } => {
                        let base_val = &regs[base.0 as usize];
                        let idx_val = &regs[index.0 as usize];
                        let new_val = regs[value.0 as usize].clone();
                        let Value::Seq(items) = base_val else {
                            return Err(self.eval.trap_error(
                                format!(
                                    "indexed path assignment requires `_seq`, got {}",
                                    base_val.nature()
                                ),
                                span,
                            ));
                        };
                        let Value::Int(idx_int) = idx_val else {
                            return Err(self.eval.trap_error(
                                format!(
                                    "sequence index must be an `int`, got {}",
                                    idx_val.nature()
                                ),
                                span,
                            ));
                        };
                        let Some(idx) = idx_int.to_usize_checked() else {
                            return Err(self.eval.trap_error(
                                format!("index {idx_int} out of bounds"),
                                span,
                            ));
                        };
                        if idx >= items.len() {
                            return Err(self.eval.trap_error(
                                format!(
                                    "index {idx} out of bounds for sequence of length {}",
                                    items.len()
                                ),
                                span,
                            ));
                        }
                        let mut updated = items.to_vec();
                        updated[idx] = new_val;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Seq(updated.into());
                        }
                    }

                    Op::MakeSeq(items) => {
                        let vals: Vec<Value> =
                            items.iter().map(|v| regs[v.0 as usize].clone()).collect();
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Seq(vals.into());
                        }
                    }

                    Op::MakeEnumeratedSet(items) => {
                        let mut vals: Vec<Value> = Vec::with_capacity(items.len());
                        for v in items {
                            let val = regs[v.0 as usize].clone();
                            if !vals.iter().any(|existing| same(existing, &val)) {
                                vals.push(val);
                            }
                        }
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] =
                                Value::EnumeratedSet(Rc::new(EnumeratedSet(vals)));
                        }
                    }

                    Op::MakeLabelSet(name) => {
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] =
                                Value::LabelSet(Rc::new(LabelSet(name.clone())));
                        }
                    }

                    Op::MakeEnum { origin, symbols } => {
                        let mut set = BTreeSet::new();
                        for sym in symbols {
                            if !set.insert(sym.clone()) {
                                return Err(self.eval.trap_error(
                                    format!("duplicate enum symbol `{sym}`"),
                                    span,
                                ));
                            }
                        }
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Nature(Nature::Enum(Rc::new(EnumDef {
                                origin: *origin,
                                symbols: set,
                            })));
                        }
                    }

                    Op::MakeTupleShape(items) => {
                        let constraints: Vec<Value> =
                            items.iter().map(|v| regs[v.0 as usize].clone()).collect();
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] =
                                Value::TupleShape(Rc::new(TupleShape(constraints)));
                        }
                    }

                    Op::MakeShape { fields, predicate } => {
                        let mut map = BTreeMap::new();
                        for (name, cv) in fields {
                            if map.contains_key(name) {
                                return Err(self.eval.trap_error(
                                    format!("duplicate field `{name}` in shape"),
                                    span,
                                ));
                            }
                            map.insert(name.clone(), regs[cv.0 as usize].clone());
                        }
                        let pred_comp = predicate
                            .as_ref()
                            .map(|p| self.build_ir_predicate(&map, p, &regs));
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Shape(Rc::new(Shape {
                                fields: map,
                                predicate: pred_comp,
                            }));
                        }
                    }

                    Op::MakePredicateSet {
                        var,
                        domain,
                        predicate,
                    } => {
                        self.eval.env.check_declaration(
                            var,
                            self.eval.modules.is_boot_site(span),
                            span,
                        )?;
                        let dom_val = domain
                            .map(|v| regs[v.0 as usize].clone())
                            .unwrap_or(Value::UniversalSet);
                        let mut fields = BTreeMap::new();
                        fields.insert(var.clone(), dom_val);
                        let pred_comp = self.build_ir_predicate(&fields, predicate, &regs);
                        let shape = Rc::new(Shape {
                            fields,
                            predicate: Some(pred_comp),
                        });
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] =
                                Value::PredicateSet(Rc::new(PredicateSet { shape }));
                        }
                    }

                    Op::MakeStruct {
                        origin,
                        slots,
                        predicate,
                    } => {
                        let mut field_map = BTreeMap::new();
                        let mut defaults_map = BTreeMap::new();
                        let mut param_order = Vec::new();
                        for s in slots {
                            if field_map.contains_key(&s.name) {
                                return Err(self.eval.trap_error(
                                    format!("duplicate slot `{}` in struct", s.name),
                                    span,
                                ));
                            }
                            field_map.insert(s.name.clone(), regs[s.constraint.0 as usize].clone());
                            if s.is_pos {
                                param_order.push(s.name.clone());
                            }
                            if let Some(dv) = s.default {
                                defaults_map.insert(s.name.clone(), regs[dv.0 as usize].clone());
                            }
                        }
                        let pred_comp = predicate
                            .as_ref()
                            .map(|p| self.build_ir_predicate(&field_map, p, &regs));
                        let shape = Rc::new(Shape {
                            fields: field_map,
                            predicate: pred_comp,
                        });
                        let def = Rc::new(StructDef::standard_with_order(
                            *origin,
                            shape,
                            Rc::new(Record(defaults_map)),
                            param_order,
                        ));
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Nature(Nature::Struct(def));
                        }
                    }

                    Op::MakeTrait {
                        def,
                        captures,
                        local_finals,
                    } => {
                        self.eval.env.check_declaration(
                            &def.self_param,
                            self.eval.modules.is_boot_site(span),
                            span,
                        )?;
                        let cap_vals: Vec<(String, Value)> = captures
                            .iter()
                            .map(|(k, v)| (k.clone(), regs[v.0 as usize].clone()))
                            .collect();
                        let mut field_map = BTreeMap::new();
                        field_map.insert(def.self_param.clone(), Value::Nature(Nature::Nature));
                        let param_space = Rc::new(Shape {
                            fields: field_map,
                            predicate: None,
                        });
                        let body_span = span.unwrap_or(Span {
                            file: crate::diag::FileId(0),
                            start: 0,
                            end: 0,
                        });
                        let body = Rc::new(ast::Stmt {
                            span: body_span,
                            kind: ast::StmtKind::Expr(ast::Expr {
                                span: body_span,
                                kind: ast::ExprKind::StructDef {
                                    origin: def.struct_origin,
                                    slots: def.slots.clone(),
                                    predicate: def.predicate.clone(),
                                },
                            }),
                        });
                        let comp = Rc::new(Computation::UserLambda {
                            origin: def.factory_origin,
                            param_space,
                            param_defaults: Rc::new(Record(BTreeMap::new())),
                            param_order: vec![def.self_param.clone()],
                            param_names: vec![def.self_param.clone()],
                            captures: cap_vals,
                            lexical_finals: self.merge_lexical_finals(local_finals),
                            result_constraint: None,
                            body,
                        });
                        let tr = self.eval.make_trait(
                            Value::Computation(comp),
                            Some(def.trait_origin),
                            span,
                        )?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Trait(tr);
                        }
                    }

                    Op::MakeParamSpace { params, predicate } => {
                        let mut field_map = BTreeMap::new();
                        let mut defaults_map = BTreeMap::new();
                        let mut order = Vec::new();
                        for p in params {
                            if field_map.contains_key(&p.name) {
                                return Err(self.eval.trap_error(
                                    format!("duplicate parameter `{}` in parameter space", p.name),
                                    span,
                                ));
                            }
                            let c = p
                                .constraint
                                .map(|v| regs[v.0 as usize].clone())
                                .unwrap_or(Value::UniversalSet);
                            field_map.insert(p.name.clone(), c);
                            if p.is_pos {
                                order.push(p.name.clone());
                            }
                            if let Some(dv) = p.default {
                                defaults_map.insert(p.name.clone(), regs[dv.0 as usize].clone());
                            }
                        }
                        let pred_comp = predicate
                            .as_ref()
                            .map(|p| self.build_ir_predicate(&field_map, p, &regs));
                        let shape = Rc::new(Shape {
                            fields: field_map,
                            predicate: pred_comp,
                        });
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::ParamSpace(Rc::new(ParamSpace {
                                shape,
                                order,
                                defaults: Rc::new(Record(defaults_map)),
                            }));
                        }
                    }

                    Op::MakeSignature {
                        param_space,
                        result,
                    } => {
                        let ps_val = regs[param_space.0 as usize].clone();
                        let Value::ParamSpace(ps) = ps_val else {
                            let msg = if result.is_some() {
                                format!(
                                    "`->` requires a `_param_space` on the left-hand side, got {}",
                                    ps_val.nature()
                                )
                            } else {
                                format!(
                                    "procedure signature `fn(...)` requires a `_param_space`, got {}",
                                    ps_val.nature()
                                )
                            };
                            return Err(self.eval.trap_error(msg, span));
                        };
                        if !ps.defaults.0.is_empty() {
                            return Err(self.eval.trap_error(
                                "signature parameter space cannot have default values",
                                span,
                            ));
                        }
                        let rc = match result {
                            Some(ir_rc) => Some(self.build_ir_result_constraint(
                                ir_rc,
                                &ps.shape,
                                &regs,
                            )?),
                            None => None,
                        };
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Signature(Rc::new(Signature {
                                input: ps.shape.clone(),
                                param_order: ps.order.clone(),
                                result: rc,
                            }));
                        }
                    }

                    Op::MakeMutual {
                        def,
                        captures,
                        local_finals,
                    } => {
                        let cap_vals: Vec<(String, Value)> = captures
                            .iter()
                            .map(|(k, v)| (k.clone(), regs[v.0 as usize].clone()))
                            .collect();
                        let span_val = span.unwrap_or(Span {
                            file: crate::diag::FileId(0),
                            start: 0,
                            end: 0,
                        });
                        self.eval
                            .env
                            .push_lexical_frame(self.merge_lexical_finals(local_finals));
                        let comp_res = self.eval.eval_mutual_with_captures(
                            def.origin,
                            &def.entries,
                            cap_vals,
                            span_val,
                        );
                        self.eval.env.pop_frame();
                        let comp = comp_res?;
                        if let Some(res) = instruction.result {
                            match comp {
                                Completion::Value(v) => regs[res.0 as usize] = v,
                                Completion::NoValue => regs[res.0 as usize] = Value::Bool(false),
                            }
                        }
                    }

                    Op::MakeClosure {
                        origin,
                        captures: cap_specs,
                        local_finals,
                        param_constraints,
                        param_defaults,
                        param_order,
                        param_predicate,
                        result_constraint,
                        body,
                        ..
                    } => {
                        let mut fields = BTreeMap::new();
                        let mut param_names = Vec::with_capacity(param_constraints.len());
                        for (pname, c_opt) in param_constraints {
                            self.eval.env.check_declaration(
                                pname,
                                self.eval.modules.is_boot_site(span),
                                span,
                            )?;
                            if fields.contains_key(pname) {
                                return Err(self.eval.trap_error(
                                    format!("duplicate parameter `{pname}` in lambda"),
                                    span,
                                ));
                            }
                            param_names.push(pname.clone());
                            let c = c_opt
                                .map(|v| regs[v.0 as usize].clone())
                                .unwrap_or(Value::UniversalSet);
                            fields.insert(pname.clone(), c);
                        }
                        let mut defaults = BTreeMap::new();
                        for (pname, dv) in param_defaults {
                            defaults.insert(pname.clone(), regs[dv.0 as usize].clone());
                        }
                        let pred_comp = param_predicate
                            .as_ref()
                            .map(|p| self.build_ir_predicate(&fields, p, &regs));
                        let param_space = Rc::new(Shape {
                            fields,
                            predicate: pred_comp,
                        });
                        let rc = match result_constraint {
                            Some(ir_rc) => Some(self.build_ir_result_constraint(
                                ir_rc,
                                &param_space,
                                &regs,
                            )?),
                            None => None,
                        };
                        let caps: Vec<(String, Value)> = cap_specs
                            .iter()
                            .map(|(k, v)| (k.clone(), regs[v.0 as usize].clone()))
                            .collect();
                        let comp = Rc::new(Computation::UserLambda {
                            origin: *origin,
                            param_space,
                            param_defaults: Rc::new(Record(defaults)),
                            param_order: param_order.clone(),
                            param_names,
                            captures: caps,
                            lexical_finals: self.merge_lexical_finals(local_finals),
                            result_constraint: rc,
                            body: body.clone(),
                        });
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Computation(comp);
                        }
                    }

                    Op::DynamicCall {
                        callee,
                        unnamed,
                        named,
                        belongs_range_receiver,
                    } => {
                        self.stats.dynamic_calls += 1;
                        let callee_val = regs[callee.0 as usize].clone();
                        let call_args =
                            self.build_resolved_args(&regs, unnamed, named, span)?;
                        let br_args = belongs_range_receiver.map(|_| call_args.clone());
                        let comp = self.exec_dynamic_call(&callee_val, call_args, span)?;
                        if let (Some(recv_id), Some(br_args)) = (belongs_range_receiver, br_args) {
                            let recv_val = regs[recv_id.0 as usize].clone();
                            self.verify_belongs_range_call(&recv_val, &br_args, &comp, span)?;
                        }
                        if let Some(res) = instruction.result {
                            match comp {
                                Completion::Value(v) => {
                                    regs[res.0 as usize] = v;
                                    is_no_value[res.0 as usize] = false;
                                }
                                Completion::NoValue => {
                                    regs[res.0 as usize] = Value::Bool(false);
                                    is_no_value[res.0 as usize] = true;
                                }
                            }
                        }
                    }

                    Op::SpreadCall {
                        callee,
                        base,
                        overrides,
                        belongs_range_receiver,
                    } => {
                        self.stats.dynamic_calls += 1;
                        let callee_val = regs[callee.0 as usize].clone();
                        let base_val = &regs[base.0 as usize];
                        let mut map = match base_val {
                            Value::Record(r) => r.0.clone(),
                            Value::StructValue(sv) => sv.members.clone(),
                            other => {
                                return Err(self.eval.trap_error(
                                    format!(
                                        "spread operand must be a record or struct-value (belonging to `has {{}}`), got {}",
                                        other.nature()
                                    ),
                                    span,
                                ));
                            }
                        };
                        let mut seen_overrides = BTreeSet::new();
                        for (k, v) in overrides {
                            if !seen_overrides.insert(k.clone()) {
                                return Err(self.eval.trap_error(
                                    format!("duplicate named override `{k}` in spread call"),
                                    span,
                                ));
                            }
                            map.insert(k.clone(), regs[v.0 as usize].clone());
                        }
                        let call_args = ResolvedCallArgs::Named(map);
                        let br_args = belongs_range_receiver.map(|_| call_args.clone());
                        let comp = self.exec_dynamic_call(&callee_val, call_args, span)?;
                        if let (Some(recv_id), Some(br_args)) = (belongs_range_receiver, br_args) {
                            let recv_val = regs[recv_id.0 as usize].clone();
                            self.verify_belongs_range_call(&recv_val, &br_args, &comp, span)?;
                        }
                        if let Some(res) = instruction.result {
                            match comp {
                                Completion::Value(v) => {
                                    regs[res.0 as usize] = v;
                                    is_no_value[res.0 as usize] = false;
                                }
                                Completion::NoValue => {
                                    regs[res.0 as usize] = Value::Bool(false);
                                    is_no_value[res.0 as usize] = true;
                                }
                            }
                        }
                    }

                    Op::EnumStart { source, check_set } => {
                        let cursor = enumeration::start(self.eval, &regs[source.0 as usize], span)?;
                        let track_dups = *check_set
                            && enumeration::tracks_set_duplicates(&regs[source.0 as usize]);
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = cursor;
                            if *check_set {
                                enum_seen.insert(res, track_dups.then(HashSet::new));
                            }
                        }
                    }

                    Op::EnumLive { cursor } => {
                        let live = enumeration::live(self.eval, &regs[cursor.0 as usize], span)?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Bool(live);
                        }
                    }

                    Op::EnumRead { cursor } => {
                        let item = enumeration::read(self.eval, &regs[cursor.0 as usize], span)?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = item;
                        }
                    }

                    Op::EnumNext { cursor } => {
                        let next = enumeration::advance(self.eval, &regs[cursor.0 as usize], span)?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = next;
                        }
                    }

                    Op::ImplTrait {
                        trait_val,
                        target_val,
                        entries,
                    } => {
                        let tr_val = regs[trait_val.0 as usize].clone();
                        let Value::Trait(tr) = tr_val else {
                            return Err(self.eval.trap_error(
                                format!("`impl` trait must be a trait, got {}", tr_val.nature()),
                                span,
                            ));
                        };
                        let nat_val = regs[target_val.0 as usize].clone();
                        let Value::Nature(nat) = nat_val else {
                            return Err(self.eval.trap_error(
                                format!("`impl` target must be a nature, got {}", nat_val.nature()),
                                span,
                            ));
                        };
                        self.eval.check_registry_authority(&tr, &nat, span)?;
                        let iface = self.eval.resolve_interface(&tr, &nat, span)?;
                        let mut fields = BTreeMap::new();
                        for (name, v) in entries {
                            if fields.insert(name.clone(), regs[v.0 as usize].clone()).is_some() {
                                return Err(self.eval.trap_error(
                                    format!("duplicate field `{name}` in `impl` block"),
                                    span,
                                ));
                            }
                        }
                        let sv = call::construct_struct_from_fields(
                            self.eval,
                            &iface,
                            &fields,
                            span,
                        )?;
                        self.eval
                            .implement_trait(&tr, &nat, Value::StructValue(sv), span)?;
                    }

                    Op::CheckDecl { name } => {
                        self.eval.env.check_declaration(
                            name,
                            self.eval.modules.is_boot_site(span),
                            span,
                        )?;
                    }

                    Op::CheckLabel { label } => {
                        if label.starts_with('_') && !self.eval.modules.is_boot_site(span) {
                            return Err(self.eval.trap_error(
                                format!("cannot define reserved label `#{label}` outside bootstrap"),
                                span,
                            ));
                        }
                    }

                    Op::StabilityPush => {
                        let cur_mode = self.eval.stability.mode();
                        self.eval.stability.push(cur_mode);
                    }

                    Op::StabilityMergeTop => {
                        let frame = self.eval.stability.pop();
                        self.eval.stability.merge_absences(frame.open_absences);
                    }

                    Op::StabilityMergeShortCircuit {
                        rhs,
                        keep_left_when,
                    } => {
                        let frame_r = self.eval.stability.pop();
                        let frame_l = self.eval.stability.pop();
                        if matches!(&regs[rhs.0 as usize], Value::Bool(b) if *b == *keep_left_when)
                        {
                            self.eval.stability.merge_absences(frame_l.open_absences);
                        }
                        self.eval.stability.merge_absences(frame_r.open_absences);
                    }

                    Op::TraitDispatch {
                        trait_val,
                        field,
                        unnamed,
                        named,
                    } => {
                        self.stats.dynamic_calls += 1;
                        let tv = regs[trait_val.0 as usize].clone();
                        let Value::Trait(tr) = tv else {
                            return Err(self.eval.trap_error(
                                format!(
                                    "trait dispatch target must be a trait, got {}",
                                    tv.nature()
                                ),
                                span,
                            ));
                        };
                        let dispatcher = Value::TraitDispatcher(tr, Rc::from(field.as_str()));
                        let call_args =
                            self.build_resolved_args(&regs, unnamed, named, span)?;
                        let comp = self.exec_dynamic_call(&dispatcher, call_args, span)?;
                        if let Some(res) = instruction.result {
                            match comp {
                                Completion::Value(v) => {
                                    regs[res.0 as usize] = v;
                                    is_no_value[res.0 as usize] = false;
                                }
                                Completion::NoValue => {
                                    regs[res.0 as usize] = Value::Bool(false);
                                    is_no_value[res.0 as usize] = true;
                                }
                            }
                        }
                    }

                    Op::DirectCall {
                        instance: target_inst,
                        captures: cap_ids,
                        args: arg_ids,
                    } => {
                        self.stats.direct_calls += 1;
                        if self.eval.call_stack.len() >= self.eval.config.max_call_depth {
                            return Err(self.eval.trap_error(
                                format!(
                                    "maximum call depth ({}) exceeded",
                                    self.eval.config.max_call_depth
                                ),
                                span,
                            ));
                        }
                        let caps: Vec<Value> =
                            cap_ids.iter().map(|v| regs[v.0 as usize].clone()).collect();
                        let call_args: Vec<Value> =
                            arg_ids.iter().map(|v| regs[v.0 as usize].clone()).collect();
                        let frame_name = self.store.instance_rc(*target_inst).name.clone();
                        self.eval.call_stack.push(StackFrame {
                            name: frame_name,
                            span,
                        });
                        let comp_res = self.exec_instance(*target_inst, &caps, &call_args);
                        self.eval.call_stack.pop();
                        let comp = comp_res?;
                        if let Some(res) = instruction.result {
                            match comp {
                                Completion::Value(v) => {
                                    regs[res.0 as usize] = v;
                                    is_no_value[res.0 as usize] = false;
                                }
                                Completion::NoValue => {
                                    regs[res.0 as usize] = Value::Bool(false);
                                    is_no_value[res.0 as usize] = true;
                                }
                            }
                        }
                    }

                    Op::NativeCall { id, args: arg_pairs } => {
                        self.stats.native_calls += 1;
                        let mut map = BTreeMap::new();
                        for (k, v) in arg_pairs {
                            map.insert(k.clone(), regs[v.0 as usize].clone());
                        }
                        let arg_rec = Value::Record(Rc::new(Record(map)));
                        let native_val = Value::Computation(Rc::new(Computation::Native {
                            id: *id,
                            origin: crate::syntax::OriginId::Builtin(0),
                            param_space: Rc::new(Shape {
                                fields: BTreeMap::new(),
                                predicate: None,
                            }),
                            param_defaults: Rc::new(Record::empty()),
                            param_order: Vec::new(),
                            captures: Vec::new(),
                        }));
                        let comp = call::invoke_value_direct(self.eval, &native_val, arg_rec, span)?;
                        if let Some(res) = instruction.result {
                            match comp {
                                Completion::Value(v) => {
                                    regs[res.0 as usize] = v;
                                    is_no_value[res.0 as usize] = false;
                                }
                                Completion::NoValue => {
                                    regs[res.0 as usize] = Value::Bool(false);
                                    is_no_value[res.0 as usize] = true;
                                }
                            }
                        }
                    }

                    Op::Guard(guard) => {
                        self.stats.guards_executed += 1;
                        self.exec_guard(guard, &regs, &is_no_value, &mut enum_seen, span)?;
                        if let Some(res) = instruction.result {
                            regs[res.0 as usize] = Value::Bool(false);
                            is_no_value[res.0 as usize] = true;
                        }
                    }

                    Op::TrapError { message } => {
                        return Err(self.eval.trap_error(message.clone(), span));
                    }

                    Op::Panic { message } => {
                        let mv = &regs[message.0 as usize];
                        match mv {
                            Value::String(s) => {
                                return Err(self.eval.trap_panic(s.to_string(), span));
                            }
                            other => {
                                return Err(self.eval.trap_error(
                                    format!(
                                        "`_panic` message must be a `string`, got {}",
                                        other.nature()
                                    ),
                                    span,
                                ));
                            }
                        }
                    }

                    Op::RegistryBarrier => {
                        // Runtime no-op; serves as an analysis barrier in Open mode.
                    }
                }
            }

            match &bb.term {
                Terminator::Jump { target, args } => {
                    let target_bb = &inst.blocks[target.0 as usize];
                    edge_vals.clear();
                    for a in args {
                        edge_vals.push((regs[a.0 as usize].clone(), is_no_value[a.0 as usize]));
                    }
                    for (p, (v, nv)) in target_bb.params.iter().zip(edge_vals.drain(..)) {
                        regs[p.val.0 as usize] = v;
                        is_no_value[p.val.0 as usize] = nv;
                    }
                    cur_bb = *target;
                }

                Terminator::Branch {
                    cond,
                    then_bb,
                    then_args,
                    else_bb,
                    else_args,
                } => {
                    let cond_val = &regs[cond.0 as usize];
                    let take_then = match cond_val {
                        Value::Bool(b) => *b,
                        other => {
                            return Err(self.eval.trap_error(
                                format!(
                                    "branch condition must belong to `bool`, got {}",
                                    other.nature()
                                ),
                                None,
                            ));
                        }
                    };
                    let (target, args) = if take_then {
                        (*then_bb, then_args)
                    } else {
                        (*else_bb, else_args)
                    };
                    let target_bb = &inst.blocks[target.0 as usize];
                    edge_vals.clear();
                    for a in args {
                        edge_vals.push((regs[a.0 as usize].clone(), is_no_value[a.0 as usize]));
                    }
                    for (p, (v, nv)) in target_bb.params.iter().zip(edge_vals.drain(..)) {
                        regs[p.val.0 as usize] = v;
                        is_no_value[p.val.0 as usize] = nv;
                    }
                    cur_bb = target;
                }

                Terminator::Return(opt_v) => {
                    return Ok(match opt_v {
                        Some(v) if !is_no_value[v.0 as usize] => {
                            Completion::Value(regs[v.0 as usize].clone())
                        }
                        _ => Completion::NoValue,
                    });
                }

                Terminator::Unreachable => {
                    return Err(self
                        .eval
                        .trap_error("entered unreachable IR block", None));
                }
            }
        }
    }

    fn build_ir_result_constraint(
        &mut self,
        ir_rc: &IrResultClause,
        input: &Rc<Shape>,
        regs: &[Value],
    ) -> Result<ResultConstraint, Signal> {
        match ir_rc {
            IrResultClause::Fixed(v) => Ok(ResultConstraint::Fixed(regs[v.0 as usize].clone())),
            IrResultClause::Dependent {
                clause,
                captures,
                local_finals,
            } => {
                let cap_vals: Vec<(String, Value)> = captures
                    .iter()
                    .map(|(k, v)| (k.clone(), regs[v.0 as usize].clone()))
                    .collect();
                let comp = Rc::new(Computation::UserLambda {
                    origin: clause.origin,
                    param_space: input.clone(),
                    param_defaults: Rc::new(Record::empty()),
                    param_order: Vec::new(),
                    param_names: input.fields.keys().cloned().collect(),
                    captures: cap_vals,
                    lexical_finals: self.merge_lexical_finals(local_finals),
                    result_constraint: None,
                    body: Rc::new(ast::Stmt {
                        span: clause.span,
                        kind: ast::StmtKind::Expr(clause.expr.clone()),
                    }),
                });
                if self.eval.result_formation_depth > 0 {
                    self.eval
                        .pending_result_purity
                        .push((comp.clone(), clause.span));
                } else if !crate::eval::analysis::is_comp_pure(self.eval, &comp) {
                    return Err(self.eval.trap_error(
                        "dependent result expression must be pure",
                        Some(clause.span),
                    ));
                }
                Ok(ResultConstraint::Dependent(DependentResult::new(comp)))
            }
        }
    }

    fn exec_dynamic_call(
        &mut self,
        callee: &Value,
        args: ResolvedCallArgs,
        span: Option<Span>,
    ) -> Result<Completion, Signal> {
        // Fast path: if `callee` is a UserLambda whose OriginId has a lowered default Instance in
        // `self.store`, dispatch into the IR VM after parameter completion!
        if let Value::Computation(comp) = callee {
            let resolved_comp = match comp.as_ref() {
                Computation::RecursiveKnot { .. } => comp.try_target(),
                _ => Some(comp.clone()),
            };
            if let Some(rc) = resolved_comp {
                if let Computation::UserLambda {
                    origin,
                    param_space,
                    param_defaults,
                    param_order,
                    param_names,
                    captures,
                    lexical_finals,
                    result_constraint,
                    ..
                } = rc.as_ref()
                {
                    if let Some(default_inst) = self.store.default_instance_for_origin(*origin) {
                            if self.eval.call_stack.len() >= self.eval.config.max_call_depth {
                                return Err(self.eval.trap_error(
                                    format!(
                                        "maximum call depth ({}) exceeded",
                                        self.eval.config.max_call_depth
                                    ),
                                    span,
                                ));
                            }
                            let supplied = match args {
                                ResolvedCallArgs::Empty => BTreeMap::new(),
                                ResolvedCallArgs::Named(m) => m,
                                ResolvedCallArgs::Positional { unnamed, mut named } => {
                                    let avail: Vec<String> = param_order
                                        .iter()
                                        .filter(|p| !named.contains_key(*p))
                                        .cloned()
                                        .collect();
                                    if unnamed.len() > avail.len() {
                                        return Err(self.eval.trap_error(
                                            format!(
                                                "too many positional arguments: expected at most {}, got {}",
                                                avail.len(),
                                                unnamed.len()
                                            ),
                                            span,
                                        ));
                                    }
                                    for (u, pname) in unnamed.into_iter().zip(avail) {
                                        named.insert(pname, u);
                                    }
                                    named
                                }
                            };
                            let completed = call::record_completion(
                                self.eval,
                                param_space,
                                param_defaults,
                                &supplied,
                                span,
                            )?;
                            let cap_vals: Vec<Value> = captures
                                .iter()
                                .map(|(_, v)| crate::model::upgrade_value_knots(v))
                                .collect();
                            let arg_vals: Vec<Value> = param_names
                                .iter()
                                .map(|n| completed.0.get(n).cloned().unwrap_or(Value::Bool(false)))
                                .collect();
                            self.eval.call_stack.push(StackFrame {
                                name: format!("lambda@{origin}"),
                                span,
                            });
                            self.eval.env.push_lexical_frame(lexical_finals.clone());
                            let exec_res = self.exec_instance(default_inst, &cap_vals, &arg_vals);
                            self.eval.env.pop_frame();
                            let checked = (|| -> Result<Completion, Signal> {
                                let out = exec_res?;
                                if let Some(res_c) = result_constraint {
                                    let expected_set = match res_c {
                                        ResultConstraint::Fixed(s) => s.clone(),
                                        ResultConstraint::Dependent(dep) => {
                                            let arg_rec = Value::Record(Rc::new(completed.clone()));
                                            self.eval.pure_eval_depth += 1;
                                            let dep_res = call::invoke_value_direct(
                                                self.eval,
                                                &Value::Computation(dep.computation.clone()),
                                                arg_rec,
                                                span,
                                            );
                                            self.eval.pure_eval_depth -= 1;
                                            match dep_res? {
                                                Completion::Value(s) => {
                                                    sets::require_set(self.eval, &s, span)?;
                                                    s
                                                }
                                                Completion::NoValue => {
                                                    return Err(self.eval.trap_error(
                                                        "dependent result constraint completed without a value",
                                                        span,
                                                    ));
                                                }
                                            }
                                        }
                                    };
                                    match &out {
                                        Completion::Value(v) => {
                                            let is_transient = self.eval.stability.mode()
                                                == StabilityMode::TransientPredicate;
                                            if !is_transient {
                                                self.eval.stability.push(StabilityMode::Strict);
                                            }
                                            let ok = sets::validate_belonging(
                                                self.eval,
                                                v,
                                                &expected_set,
                                                span,
                                            );
                                            if !is_transient {
                                                let stab = self.eval.stability.finish_strict(span);
                                                if !ok? {
                                                    return Err(self.eval.trap_error(
                                                        format!(
                                                            "return value {v} does not belong to result constraint {expected_set}"
                                                        ),
                                                        span,
                                                    ));
                                                }
                                                stab?;
                                            } else if !ok? {
                                                return Err(self.eval.trap_error(
                                                    format!(
                                                        "return value {v} does not belong to result constraint {expected_set}"
                                                    ),
                                                    span,
                                                ));
                                            }
                                        }
                                        Completion::NoValue => {
                                            return Err(self.eval.trap_error(
                                                "result-constrained lambda completed without a value",
                                                span,
                                            ));
                                        }
                                    }
                                }
                                Ok(out)
                            })();
                            self.eval.call_stack.pop();
                            return checked;
                    }
                }
            }
        }

        call::call_from_syntax(self.eval, callee, args, span)
    }

    fn exec_guard(
        &mut self,
        guard: &GuardOp,
        regs: &[Value],
        is_no_value: &[bool],
        enum_seen: &mut HashMap<ValId, Option<HashSet<SameKey>>>,
        span: Option<Span>,
    ) -> Result<(), Signal> {
        match guard {
            GuardOp::Belongs {
                val,
                set,
                stable_required,
                context,
            } => {
                let v = &regs[val.0 as usize];
                let s = &regs[set.0 as usize];
                let is_transient = self.eval.stability.mode() == StabilityMode::TransientPredicate;
                let use_strict = *stable_required && !is_transient;
                if use_strict {
                    self.eval.stability.push(StabilityMode::Strict);
                }
                let ok = sets::validate_belonging(self.eval, v, s, span);
                if use_strict {
                    let stab = self.eval.stability.finish_strict(span);
                    if !ok? {
                        return Err(self.eval.trap_error(
                            format!("value {v} does not belong to constraint {s} in `{context}`"),
                            span,
                        ));
                    }
                    stab?;
                } else if !ok? {
                    return Err(self.eval.trap_error(
                        format!("value {v} does not belong to constraint {s} in `{context}`"),
                        span,
                    ));
                }
                Ok(())
            }

            GuardOp::RequireSet { val } => sets::require_set(self.eval, &regs[val.0 as usize], span),

            GuardOp::RequireBool { val } => {
                let _ = sets::check_is_bool(self.eval, &regs[val.0 as usize], span)?;
                Ok(())
            }

            GuardOp::Value { val } => {
                if is_no_value[val.0 as usize] {
                    return Err(self.eval.trap_error(
                        "expression in value context completed normally without yielding a value",
                        span,
                    ));
                }
                Ok(())
            }

            GuardOp::HasField {
                obj,
                field,
                allow_trait,
            } => {
                let o = &regs[obj.0 as usize];
                match o {
                    Value::Record(r) if r.0.contains_key(field) => Ok(()),
                    Value::StructValue(sv) if sv.members.contains_key(field) => Ok(()),
                    Value::Nature(Nature::Enum(edef)) if edef.symbols.contains(field) => Ok(()),
                    Value::Trait(_) if *allow_trait => Ok(()),
                    _ => Err(self.eval.trap_error(
                        format!("value of nature {} has no field `{field}`", o.nature()),
                        span,
                    )),
                }
            }

            GuardOp::CanDeref { val } => {
                let v = &regs[val.0 as usize];
                let Some(deref_tr) = self.eval.registry.dereferenceable_trait.clone() else {
                    return Err(self.eval.trap_error("`_Dereferenceable` trait not registered", span));
                };
                let nat = v.nature();
                let Some(impl_sv) = self.eval.registry.get_implementation(&deref_tr, &nat) else {
                    return Err(self.eval.trap_error(
                        format!("nature {nat} does not implement `_Dereferenceable`"),
                        span,
                    ));
                };
                let can_fn = impl_sv.members.get("can_deref").cloned().ok_or_else(|| {
                    self.eval
                        .trap_error("`_Dereferenceable` missing `can_deref`", span)
                })?;
                let mut m = BTreeMap::new();
                m.insert("self".to_string(), v.clone());
                let res = call::invoke_value_direct(
                    self.eval,
                    &can_fn,
                    Value::Record(Rc::new(Record(m))),
                    span,
                )?;
                match res {
                    Completion::Value(Value::Bool(true)) => Ok(()),
                    _ => Err(self
                        .eval
                        .trap_error("value cannot be dereferenced (`can_deref` was false)", span)),
                }
            }

            GuardOp::CanIndex { base, index } => {
                let bv = &regs[base.0 as usize];
                let iv = &regs[index.0 as usize];
                match (bv, iv) {
                    (Value::Seq(items), Value::Int(i)) => {
                        let ok = i
                            .to_usize_checked()
                            .map(|idx| idx < items.len())
                            .unwrap_or(false);
                        if ok {
                            Ok(())
                        } else {
                            Err(self.eval.trap_error(
                                format!("sequence index {i} out of bounds (len {})", items.len()),
                                span,
                            ))
                        }
                    }
                    (Value::Trait(tr), Value::Nature(nat)) => {
                        if self.eval.registry.implements(tr, nat) {
                            Ok(())
                        } else {
                            Err(self.eval.trap_error(
                                format!("nature {nat} does not implement trait"),
                                span,
                            ))
                        }
                    }
                    _ => {
                        // General `_Indexable.can_index` protocol check.
                        let Some(idx_tr) = self.eval.registry.indexable_trait.clone() else {
                            return Err(self.eval.trap_error(
                                format!("cannot index value of nature {}", bv.nature()),
                                span,
                            ));
                        };
                        let nat = bv.nature();
                        let Some(impl_sv) = self.eval.registry.get_implementation(&idx_tr, &nat)
                        else {
                            return Err(self.eval.trap_error(
                                format!("nature {nat} does not implement `_Indexable`"),
                                span,
                            ));
                        };
                        let can_fn = impl_sv.members.get("can_index").cloned().ok_or_else(|| {
                            self.eval
                                .trap_error("`_Indexable` missing `can_index`", span)
                        })?;
                        let mut m = BTreeMap::new();
                        m.insert("self".to_string(), bv.clone());
                        m.insert("index".to_string(), iv.clone());
                        let res = call::invoke_value_direct(
                            self.eval,
                            &can_fn,
                            Value::Record(Rc::new(Record(m))),
                            span,
                        )?;
                        match res {
                            Completion::Value(Value::Bool(true)) => Ok(()),
                            _ => Err(self
                                .eval
                                .trap_error("indexing precondition `can_index` failed", span)),
                        }
                    }
                }
            }

            GuardOp::TraitImpl {
                trait_val,
                receiver,
            } => {
                let tv = &regs[trait_val.0 as usize];
                let rv = &regs[receiver.0 as usize];
                let Value::Trait(tr) = tv else {
                    return Err(self.eval.trap_error("expected trait in GuardTraitImpl", span));
                };
                if self.eval.registry.implements(tr, &rv.nature()) {
                    Ok(())
                } else {
                    Err(self.eval.trap_error(
                        format!("nature {} does not implement trait", rv.nature()),
                        span,
                    ))
                }
            }

            GuardOp::ArithDomain { op, left, right } => {
                let lv = &regs[left.0 as usize];
                let rv = &regs[right.0 as usize];
                if let (Value::Int(_), Value::Int(b)) = (lv, rv) {
                    if matches!(op, BinaryOp::Div | BinaryOp::Mod) && b.is_zero() {
                        return Err(self
                            .eval
                            .trap_error("integer division or remainder by zero", span));
                    }
                    return Ok(());
                }
                // Non-int arithmetic checked during protocol dispatch in `exec_binary`.
                Ok(())
            }

            GuardOp::Orderable { left, right } => {
                let lv = &regs[left.0 as usize];
                let rv = &regs[right.0 as usize];
                if !same_nature(&lv.nature(), &rv.nature()) {
                    return Err(self.eval.trap_error(
                        format!(
                            "ordered operands must have the same nature, got {} and {}",
                            lv.nature(),
                            rv.nature()
                        ),
                        span,
                    ));
                }
                if !sets::is_orderable_nature(self.eval, &lv.nature()) {
                    return Err(self.eval.trap_error(
                        format!("nature {} does not implement `_Orderable`", lv.nature()),
                        span,
                    ));
                }
                Ok(())
            }

            GuardOp::Invariant { val, predicate } => {
                let v = regs[val.0 as usize].clone();
                let p = regs[predicate.0 as usize].clone();
                let res = call::invoke_value_direct(self.eval, &p, v, span)?;
                match res {
                    Completion::Value(Value::Bool(true)) => Ok(()),
                    _ => Err(self.eval.trap_error("invariant check failed", span)),
                }
            }

            GuardOp::SeqIndex { base, index } => {
                let b = &regs[base.0 as usize];
                let idx_val = &regs[index.0 as usize];
                let Value::Seq(items) = b else {
                    return Err(self.eval.trap_error(
                        format!(
                            "indexed path assignment requires `_seq`, got {}",
                            b.nature()
                        ),
                        span,
                    ));
                };
                let Value::Int(idx_int) = idx_val else {
                    return Err(self.eval.trap_error(
                        format!(
                            "sequence index must be an `int`, got {}",
                            idx_val.nature()
                        ),
                        span,
                    ));
                };
                let Some(idx) = idx_int.to_usize_checked() else {
                    return Err(self.eval.trap_error(
                        format!("index {idx_int} out of bounds"),
                        span,
                    ));
                };
                if idx >= items.len() {
                    return Err(self.eval.trap_error(
                        format!(
                            "index {idx} out of bounds for sequence of length {}",
                            items.len()
                        ),
                        span,
                    ));
                }
                Ok(())
            }

            GuardOp::EnumSetItem {
                source,
                item,
                loop_id,
            } => {
                let src_val = &regs[source.0 as usize];
                let item_val = &regs[item.0 as usize];
                let seen_opt = enum_seen
                    .get_mut(loop_id)
                    .and_then(|opt| opt.as_mut());
                let fact = enumeration::check_set_item(
                    self.eval,
                    src_val,
                    item_val,
                    seen_opt,
                    span,
                )?;
                self.eval.env.remember(fact);
                Ok(())
            }

            GuardOp::PromiseBelongs { val, set } => {
                let candidate = regs[val.0 as usize].clone();
                let target_set = regs[set.0 as usize].clone();
                let revision = self.eval.registry.revision();
                let observations = self.eval.stability.absence_observations;
                let passed = sets::belongs(self.eval, &candidate, &target_set, span)?;
                let stable = self.eval.stability.absence_observations == observations;
                if !passed {
                    return Err(self.eval.trap_panic("`_promise` condition failed", span));
                }
                self.eval.env.remember(crate::eval::env::BelongingFact {
                    candidate,
                    set: target_set,
                    revision,
                    stable,
                });
                Ok(())
            }

            GuardOp::Promise { cond } => match &regs[cond.0 as usize] {
                Value::Bool(true) => Ok(()),
                Value::Bool(false) => Err(self.eval.trap_panic("`_promise` condition failed", span)),
                other => Err(self.eval.trap_error(
                    format!("`_promise` condition must be `bool`, got {}", other.nature()),
                    span,
                )),
            },
        }
    }

    fn exec_binary(
        &mut self,
        op: BinaryOp,
        lv: &Value,
        rv: &Value,
        span: Option<Span>,
    ) -> Result<Value, Signal> {
        // Fast path for `int` arithmetic and comparisons (avoids trait/BTreeMap overhead).
        if let (Value::Int(a), Value::Int(b)) = (lv, rv) {
            match op {
                BinaryOp::Add => return Ok(Value::Int(a.add(b))),
                BinaryOp::Sub => return Ok(Value::Int(a.sub(b))),
                BinaryOp::Mul => return Ok(Value::Int(a.mul(b))),
                BinaryOp::Div => {
                    let q = a
                        .div(b)
                        .ok_or_else(|| self.eval.trap_error("integer division by zero", span))?;
                    return Ok(Value::Int(q));
                }
                BinaryOp::Mod => {
                    let r = a
                        .rem(b)
                        .ok_or_else(|| self.eval.trap_error("integer remainder by zero", span))?;
                    return Ok(Value::Int(r));
                }
                BinaryOp::Lt => return Ok(Value::Bool(a < b)),
                BinaryOp::Le => return Ok(Value::Bool(a <= b)),
                BinaryOp::Gt => return Ok(Value::Bool(a > b)),
                BinaryOp::Ge => return Ok(Value::Bool(a >= b)),
                BinaryOp::Eq => return Ok(Value::Bool(a == b)),
                BinaryOp::Ne => return Ok(Value::Bool(a != b)),
                _ => {}
            }
        }

        match op {
            BinaryOp::Eq => Ok(Value::Bool(same(lv, rv))),
            BinaryOp::Ne => Ok(Value::Bool(!same(lv, rv))),
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                let ord = sets::orderable_cmp(self.eval, lv, rv, span)?;
                let b = match op {
                    BinaryOp::Lt => ord == std::cmp::Ordering::Less,
                    BinaryOp::Le => ord != std::cmp::Ordering::Greater,
                    BinaryOp::Gt => ord == std::cmp::Ordering::Greater,
                    BinaryOp::Ge => ord != std::cmp::Ordering::Less,
                    _ => unreachable!(),
                };
                Ok(Value::Bool(b))
            }
            BinaryOp::In => Ok(Value::Bool(sets::belongs(self.eval, lv, rv, span)?)),
            BinaryOp::NotIn => Ok(Value::Bool(!sets::belongs(self.eval, lv, rv, span)?)),
            BinaryOp::Union => Ok(Value::ComposedSet(Rc::new(ComposedSet::Union(
                lv.clone(),
                rv.clone(),
            )))),
            BinaryOp::Diff => {
                let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(rv.clone())));
                Ok(Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                    lv.clone(),
                    comp,
                ))))
            }
            BinaryOp::Intersect => Ok(Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                lv.clone(),
                rv.clone(),
            )))),
            BinaryOp::RangeHalf => Ok(Value::RangeSet(Rc::new(RangeSet::two_bounded(
                lv.clone(),
                rv.clone(),
                RangeKind::HalfOpen,
            )))),
            BinaryOp::RangeClosed => Ok(Value::RangeSet(Rc::new(RangeSet::two_bounded(
                lv.clone(),
                rv.clone(),
                RangeKind::Closed,
            )))),
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                let (trait_opt, trait_name, method_name) = match op {
                    BinaryOp::Add => (self.eval.registry.add_trait.clone(), "_Add", "add"),
                    BinaryOp::Sub => (self.eval.registry.sub_trait.clone(), "_Sub", "sub"),
                    BinaryOp::Mul => (self.eval.registry.mul_trait.clone(), "_Mul", "mul"),
                    BinaryOp::Div => (self.eval.registry.div_trait.clone(), "_Div", "div"),
                    BinaryOp::Mod => (self.eval.registry.rem_trait.clone(), "_Rem", "rem"),
                    _ => unreachable!(),
                };
                let Some(tr) = trait_opt else {
                    return Err(self.eval.trap_error(
                        format!(
                            "arithmetic operator requires `int` operands, got {} and {}",
                            lv.nature(),
                            rv.nature()
                        ),
                        span,
                    ));
                };
                let nat = lv.nature();
                let Some(impl_sv) = self.eval.registry.get_implementation(&tr, &nat) else {
                    return Err(self.eval.trap_error(
                        format!("nature {nat} does not implement `{trait_name}`"),
                        span,
                    ));
                };
                let op_fn = impl_sv
                    .members
                    .get(method_name)
                    .cloned()
                    .ok_or_else(|| {
                        self.eval.trap_error(
                            format!("`{trait_name}` implementation missing `{method_name}`"),
                            span,
                        )
                    })?;
                let mut m = BTreeMap::new();
                m.insert("self".to_string(), lv.clone());
                m.insert("rhs".to_string(), rv.clone());
                match call::invoke_value_direct(
                    self.eval,
                    &op_fn,
                    Value::Record(Rc::new(Record(m))),
                    span,
                )? {
                    Completion::Value(v) => Ok(v),
                    Completion::NoValue => Err(self.eval.trap_error(
                        format!("`{trait_name}.{method_name}` completed without value"),
                        span,
                    )),
                }
            }
            BinaryOp::And | BinaryOp::Or => unreachable!("short-circuit lowered to CFG"),
        }
    }

    fn exec_unary(&mut self, op: UnaryOp, v: &Value, span: Option<Span>) -> Result<Value, Signal> {
        match op {
            UnaryOp::Not => match v {
                Value::Bool(b) => Ok(Value::Bool(!b)),
                other => Err(self.eval.trap_error(
                    format!("`!` requires `bool`, got {}", other.nature()),
                    span,
                )),
            },
            UnaryOp::Neg => match v {
                Value::Int(i) => Ok(Value::Int(i.neg())),
                other => {
                    let Some(neg_tr) = self.eval.registry.neg_trait.clone() else {
                        return Err(self.eval.trap_error(
                            format!("unary `-` not implemented for {}", other.nature()),
                            span,
                        ));
                    };
                    let nat = other.nature();
                    let Some(impl_sv) = self.eval.registry.get_implementation(&neg_tr, &nat) else {
                        return Err(self.eval.trap_error(
                            format!("unary `-` not implemented for {nat}"),
                            span,
                        ));
                    };
                    let neg_fn = impl_sv.members.get("neg").cloned().ok_or_else(|| {
                        self.eval.trap_error("`_Neg` implementation missing `neg`", span)
                    })?;
                    let mut m = BTreeMap::new();
                    m.insert("self".to_string(), other.clone());
                    let res = call::invoke_value_direct(
                        self.eval,
                        &neg_fn,
                        Value::Record(Rc::new(Record(m))),
                        span,
                    );
                    match res? {
                        Completion::Value(out) => Ok(out),
                        Completion::NoValue => Err(self
                            .eval
                            .trap_error("`_Neg.neg` completed without a value", span)),
                    }
                }
            },
            UnaryOp::Complement => {
                Ok(Value::ComposedSet(Rc::new(ComposedSet::Complement(v.clone()))))
            }
            UnaryOp::DerefSet => Ok(Value::DerefSet(Rc::new(DerefSet(v.clone())))),
            UnaryOp::Deref => {
                let Some(deref_tr) = self.eval.registry.dereferenceable_trait.clone() else {
                    return Err(self
                        .eval
                        .trap_error("`_Dereferenceable` trait not registered", span));
                };
                let nat = v.nature();
                let Some(impl_sv) = self.eval.registry.get_implementation(&deref_tr, &nat) else {
                    return Err(self.eval.trap_error(
                        format!("nature {nat} does not implement `_Dereferenceable`"),
                        span,
                    ));
                };
                let deref_fn = impl_sv.members.get("deref").cloned().ok_or_else(|| {
                    self.eval
                        .trap_error("`_Dereferenceable` missing `deref`", span)
                })?;
                let mut m = BTreeMap::new();
                m.insert("self".to_string(), v.clone());
                match call::invoke_value_direct(
                    self.eval,
                    &deref_fn,
                    Value::Record(Rc::new(Record(m))),
                    span,
                )? {
                    Completion::Value(out) => Ok(out),
                    Completion::NoValue => Err(self
                        .eval
                        .trap_error("`deref` completed without a value", span)),
                }
            }
            UnaryOp::CmpEq => Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v.clone()])))),
            UnaryOp::CmpNe => {
                let single = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v.clone()])));
                Ok(Value::ComposedSet(Rc::new(ComposedSet::Complement(single))))
            }
            UnaryOp::CmpLt => Ok(Value::RangeSet(Rc::new(RangeSet::below(v.clone(), false)))),
            UnaryOp::CmpLe => Ok(Value::RangeSet(Rc::new(RangeSet::below(v.clone(), true)))),
            UnaryOp::CmpGt => Ok(Value::RangeSet(Rc::new(RangeSet::above(v.clone(), false)))),
            UnaryOp::CmpGe => Ok(Value::RangeSet(Rc::new(RangeSet::above(v.clone(), true)))),
        }
    }

    fn exec_get_field(
        &mut self,
        obj: &Value,
        field: &str,
        span: Option<Span>,
    ) -> Result<Value, Signal> {
        match obj {
            Value::Record(r) => r.0.get(field).cloned().ok_or_else(|| {
                self.eval
                    .trap_error(format!("record has no field `{field}`"), span)
            }),
            Value::StructValue(sv) => sv.members.get(field).cloned().ok_or_else(|| {
                self.eval
                    .trap_error(format!("struct has no member `{field}`"), span)
            }),
            Value::Nature(Nature::Enum(edef)) => {
                if edef.symbols.contains(field) {
                    Ok(Value::EnumValue(Rc::new(EnumValue {
                        def: edef.clone(),
                        symbol: field.to_string(),
                    })))
                } else {
                    Err(self
                        .eval
                        .trap_error(format!("enum has no symbol `{field}`"), span))
                }
            }
            Value::Trait(tr) => Ok(Value::TraitDispatcher(tr.clone(), Rc::from(field))),
            other => Err(self.eval.trap_error(
                format!("cannot access field `{field}` on {}", other.nature()),
                span,
            )),
        }
    }

    fn exec_index(
        &mut self,
        base: &Value,
        index: &Value,
        span: Option<Span>,
    ) -> Result<Value, Signal> {
        match (base, index) {
            (Value::Seq(items), Value::Int(i)) => {
                let idx = i.to_usize_checked().ok_or_else(|| {
                    self.eval
                        .trap_error(format!("sequence index {i} out of bounds"), span)
                })?;
                items.get(idx).cloned().ok_or_else(|| {
                    self.eval.trap_error(
                        format!("sequence index {i} out of bounds (len {})", items.len()),
                        span,
                    )
                })
            }
            (Value::Trait(tr), Value::Nature(nat)) => {
                let impl_sv = self
                    .eval
                    .get_trait_implementation(tr, nat, span)?
                    .ok_or_else(|| {
                        self.eval.trap_error(
                            format!("nature {nat} does not implement trait"),
                            span,
                        )
                    })?;
                Ok(Value::StructValue(impl_sv))
            }
            _ => {
                let Some(idx_tr) = self.eval.registry.indexable_trait.clone() else {
                    return Err(self.eval.trap_error(
                        format!("cannot index value of nature {}", base.nature()),
                        span,
                    ));
                };
                let nat = base.nature();
                let Some(impl_sv) = self.eval.registry.get_implementation(&idx_tr, &nat) else {
                    return Err(self.eval.trap_error(
                        format!("nature {nat} does not implement `_Indexable`"),
                        span,
                    ));
                };
                let idx_fn = impl_sv.members.get("index").cloned().ok_or_else(|| {
                    self.eval.trap_error("`_Indexable` missing `index`", span)
                })?;
                let mut m = BTreeMap::new();
                m.insert("self".to_string(), base.clone());
                m.insert("index".to_string(), index.clone());
                match call::invoke_value_direct(
                    self.eval,
                    &idx_fn,
                    Value::Record(Rc::new(Record(m))),
                    span,
                )? {
                    Completion::Value(v) => Ok(v),
                    Completion::NoValue => Err(self
                        .eval
                        .trap_error("`index` completed without a value", span)),
                }
            }
        }
    }
    fn build_resolved_args(
        &self,
        regs: &[Value],
        unnamed: &[ValId],
        named: &[(String, ValId)],
        span: Option<Span>,
    ) -> Result<ResolvedCallArgs, Signal> {
        if unnamed.is_empty() && named.is_empty() {
            Ok(ResolvedCallArgs::Empty)
        } else if unnamed.is_empty() {
            let mut map = BTreeMap::new();
            for (k, v) in named {
                if map.insert(k.clone(), regs[v.0 as usize].clone()).is_some() {
                    return Err(self
                        .eval
                        .trap_error(format!("duplicate named argument `{k}`"), span));
                }
            }
            Ok(ResolvedCallArgs::Named(map))
        } else {
            let u: Vec<Value> = unnamed.iter().map(|v| regs[v.0 as usize].clone()).collect();
            let mut map = BTreeMap::new();
            for (k, v) in named {
                if map.insert(k.clone(), regs[v.0 as usize].clone()).is_some() {
                    return Err(self
                        .eval
                        .trap_error(format!("duplicate named argument `{k}`"), span));
                }
            }
            Ok(ResolvedCallArgs::Positional {
                unnamed: u,
                named: map,
            })
        }
    }
    fn build_ir_predicate(
        &self,
        fields: &BTreeMap<String, Value>,
        pred: &IrPredicate,
        regs: &[Value],
    ) -> Rc<Computation> {
        let captures: Vec<(String, Value)> = pred
            .captures
            .iter()
            .map(|(k, v)| (k.clone(), regs[v.0 as usize].clone()))
            .collect();
        let param_space = Rc::new(Shape {
            fields: fields.clone(),
            predicate: None,
        });
        Rc::new(Computation::PredicateLambda {
            origin: pred.clause.origin,
            param_space,
            captures,
            lexical_finals: self.merge_lexical_finals(&pred.local_finals),
            expr: Rc::new((*pred.clause.expr).clone()),
        })
    }
}

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::{sets, Evaluator};
use crate::ir::lower::Lowerer;
use crate::ir::query::extract_constraint_result_bound;
use crate::ir::refine::{compute_rpo, singleton};
use crate::ir::types::{BasicBlock, BlockId, InstanceId, Op, Template, Terminator, ValId};
use crate::model::{
    same, ComposedSet, EnumValue, EnumeratedSet, LabelSet, Nature, RangeKind, RangeSet, Record,
    Shape, TupleShape, Value,
};
use crate::syntax::ast::{BinaryOp, UnaryOp};

const MAX_WARN_DEPTH: usize = 24;

/// Runs IR-based lexical diagnostic warnings (`disjoint-natures`) on a lowered top-level
/// statement [`InstanceId`] before execution.
pub fn check_instance_warnings(eval: &mut Evaluator, iid: InstanceId) {
    let tid = eval.ir_store.borrow().instance(iid).key.template;
    let template = eval.ir_store.borrow().template(tid).clone();
    analyze_template_warnings(eval, &template, &[], &[], MAX_WARN_DEPTH);
}

#[derive(Clone)]
struct WarnEnv {
    vals: Vec<Value>,
    globals: HashMap<String, Value>,
    val_global_origin: Vec<Option<String>>,
}

fn empty_set() -> Value {
    Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
}

fn as_singleton(v: &Value) -> Option<&Value> {
    if let Value::EnumeratedSet(es) = v {
        if es.0.len() == 1 {
            return Some(&es.0[0]);
        }
    }
    None
}

fn is_empty_range(eval: &mut Evaluator, r: &Value) -> bool {
    if r.is_empty_enumerated_set() {
        return true;
    }
    matches!(
        sets::natures_in_set(eval, r, eval.config.proof_budget, None),
        Ok(Value::EnumeratedSet(es)) if es.0.is_empty()
    )
}

fn env_has_empty_entry(vals: &[Value]) -> bool {
    vals.iter().any(|v| v.is_empty_enumerated_set())
}

fn union_depth(v: &Value) -> usize {
    match v {
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) => 1 + union_depth(a).max(union_depth(b)),
            _ => 0,
        },
        _ => 0,
    }
}

fn bounded_union(a: Value, b: Value) -> Value {
    if union_depth(&a) >= 4 || union_depth(&b) >= 4 {
        return Value::UniversalSet;
    }
    sets::union_ranges(a, b)
}

fn check_disjoint_natures(
    eval: &mut Evaluator,
    op: BinaryOp,
    lhs_range: &Value,
    rhs_range: &Value,
    span: Option<Span>,
) {
    let Some(span) = span else {
        return;
    };
    if is_empty_range(eval, lhs_range) || is_empty_range(eval, rhs_range) {
        return;
    }

    match op {
        BinaryOp::Eq | BinaryOp::Ne => {
            let Ok(Value::EnumeratedSet(la)) =
                sets::natures_in_set(eval, lhs_range, eval.config.proof_budget, None)
            else {
                return;
            };
            let Ok(Value::EnumeratedSet(rb)) =
                sets::natures_in_set(eval, rhs_range, eval.config.proof_budget, None)
            else {
                return;
            };
            if la.0.is_empty() || rb.0.is_empty() {
                return;
            }
            if !la.0.iter().any(|a| rb.contains(a)) {
                let msg = if op == BinaryOp::Eq {
                    "comparison `==` between disjoint natures always yields `false`"
                } else {
                    "comparison `!=` between disjoint natures always yields `true`"
                };
                eval.emit_warning("analysis", "disjoint-natures", msg, Some(span));
            }
        }

        BinaryOp::In | BinaryOp::NotIn => {
            let Value::EnumeratedSet(rhs_sets) = rhs_range else {
                return;
            };
            if rhs_sets.0.is_empty() || !rhs_sets.0.iter().all(|s| sets::is_set(eval, s)) {
                return;
            }
            let mut target_natures: Vec<Value> = Vec::new();
            for s in &rhs_sets.0 {
                let Ok(Value::EnumeratedSet(ns)) =
                    sets::natures_in_set(eval, s, eval.config.proof_budget, None)
                else {
                    return;
                };
                for n in &ns.0 {
                    if !target_natures.iter().any(|existing| same(existing, n)) {
                        target_natures.push(n.clone());
                    }
                }
            }
            if !target_natures.is_empty() {
                let Ok(Value::EnumeratedSet(la)) =
                    sets::natures_in_set(eval, lhs_range, eval.config.proof_budget, None)
                else {
                    return;
                };
                if la.0.is_empty()
                    || la
                        .0
                        .iter()
                        .any(|a| target_natures.iter().any(|b| same(a, b)))
                {
                    return;
                }
            }
            let msg = if op == BinaryOp::In {
                "belonging test `∈` with disjoint natures can never yield `true`"
            } else {
                "non-belonging test `∉` with disjoint natures can never yield `false`"
            };
            eval.emit_warning("analysis", "disjoint-natures", msg, Some(span));
        }

        _ => {}
    }
}

fn merge_warn_envs(envs: &[WarnEnv]) -> WarnEnv {
    let mut base = envs[0].clone();
    for other in &envs[1..] {
        for (i, v) in base.vals.iter_mut().enumerate() {
            *v = bounded_union(v.clone(), other.vals[i].clone());
        }
        for (i, g) in base.val_global_origin.iter_mut().enumerate() {
            if *g != other.val_global_origin[i] {
                *g = None;
            }
        }
        let keys: Vec<String> = base.globals.keys().cloned().collect();
        for k in keys {
            if let Some(ov) = other.globals.get(&k) {
                let bv = base.globals.get(&k).unwrap().clone();
                base.globals.insert(k, bounded_union(bv, ov.clone()));
            } else {
                base.globals.remove(&k);
            }
        }
    }
    base
}

fn bind_warn_edge_args(target_bb: &BasicBlock, args: &[ValId], env: &mut WarnEnv) {
    for (bp, arg) in target_bb.params.iter().zip(args.iter()) {
        env.vals[bp.val.0 as usize] = env.vals[arg.0 as usize].clone();
        env.val_global_origin[bp.val.0 as usize] = env.val_global_origin[arg.0 as usize].clone();
    }
}

fn refine_warn_condition(
    eval: &mut Evaluator,
    cond: ValId,
    truth: bool,
    def_ops: &HashMap<ValId, Op>,
    env: &mut WarnEnv,
) {
    env.vals[cond.0 as usize] = singleton(Value::Bool(truth));
    let Some(op) = def_ops.get(&cond) else {
        return;
    };
    match op {
        Op::Copy(src) => refine_warn_condition(eval, *src, truth, def_ops, env),
        Op::Unary {
            op: UnaryOp::Not,
            operand,
        } => refine_warn_condition(eval, *operand, !truth, def_ops, env),
        Op::Binary { op, left, right } => match op {
            BinaryOp::In | BinaryOp::NotIn => {
                let effective_in = if *op == BinaryOp::In { truth } else { !truth };
                if let Some(target_set) = as_singleton(&env.vals[right.0 as usize]).cloned() {
                    if !sets::is_set(eval, &target_set)
                        || sets::constraint_depends_on_open_trait(eval, &target_set)
                    {
                        return;
                    }
                    let fact = if effective_in {
                        target_set
                    } else {
                        Value::ComposedSet(Rc::new(ComposedSet::Complement(target_set)))
                    };
                    let prev = env.vals[left.0 as usize].clone();
                    let narrowed = sets::intersect_constraints(prev, fact.clone());
                    env.vals[left.0 as usize] = narrowed;
                    if let Some(gname) = env.val_global_origin[left.0 as usize].clone() {
                        if let Some(gprev) = env.globals.get(&gname).cloned() {
                            env.globals
                                .insert(gname, sets::intersect_constraints(gprev, fact));
                        }
                    }
                }
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                let is_eq = if *op == BinaryOp::Eq { truth } else { !truth };
                for (var_id, val_id) in [(*left, *right), (*right, *left)] {
                    if let Some(val) = as_singleton(&env.vals[val_id.0 as usize]).cloned() {
                        let s = singleton(val);
                        let fact = if is_eq {
                            s
                        } else {
                            Value::ComposedSet(Rc::new(ComposedSet::Complement(s)))
                        };
                        let prev = env.vals[var_id.0 as usize].clone();
                        let narrowed = sets::intersect_constraints(prev, fact.clone());
                        env.vals[var_id.0 as usize] = narrowed;
                        if let Some(gname) = env.val_global_origin[var_id.0 as usize].clone() {
                            if let Some(gprev) = env.globals.get(&gname).cloned() {
                                env.globals
                                    .insert(gname, sets::intersect_constraints(gprev, fact));
                            }
                        }
                    }
                }
            }
            _ => {}
        },
        _ => {}
    }
}

fn analyze_template_warnings(
    eval: &mut Evaluator,
    template: &Template,
    capture_constraints: &[Value],
    param_constraints: &[Value],
    depth: usize,
) {
    if depth == 0 || template.blocks.is_empty() {
        return;
    }

    let rpo = compute_rpo(&template.blocks);
    let mut def_ops: HashMap<ValId, Op> = HashMap::new();
    for &bb_id in &rpo {
        for inst in &template.blocks[bb_id.0 as usize].insts {
            if let Some(res) = inst.result {
                def_ops.insert(res, inst.op.clone());
            }
        }
    }

    let mut entry_env = WarnEnv {
        vals: vec![Value::UniversalSet; template.next_val as usize],
        globals: HashMap::new(),
        val_global_origin: vec![None; template.next_val as usize],
    };

    let n_caps = template.capture_names.len();
    for (i, c) in capture_constraints.iter().enumerate() {
        if let Some(bp) = template.blocks[0].params.get(i) {
            entry_env.vals[bp.val.0 as usize] = c.clone();
        }
    }
    for (j, c) in param_constraints.iter().enumerate() {
        if let Some(bp) = template.blocks[0].params.get(n_caps + j) {
            if is_empty_range(eval, c) {
                // Dead function body with empty parameter constraint (e.g., `x: int ∩ string`).
                return;
            }
            entry_env.vals[bp.val.0 as usize] = c.clone();
        }
    }

    let mut block_in_envs: HashMap<BlockId, Vec<WarnEnv>> = HashMap::new();
    let mut block_in_args: HashMap<BlockId, Vec<Vec<ValId>>> = HashMap::new();
    block_in_envs.insert(BlockId(0), vec![entry_env]);
    block_in_args.insert(BlockId(0), vec![Vec::new()]);

    let mut pending_closures: Vec<(Template, Vec<Value>, Vec<Value>)> = Vec::new();

    for &bb_id in &rpo {
        let Some(incoming) = block_in_envs.get(&bb_id).cloned() else {
            continue;
        };
        if incoming.is_empty() {
            continue;
        }
        let mut env = merge_warn_envs(&incoming);
        let bb = &template.blocks[bb_id.0 as usize];

        if bb.is_loop_header {
            // Widen loop-carried mutable bindings and modified globals to declared constraints.
            for p in &bb.params {
                if let Some(dc_val) = p.declared_constraint {
                    env.vals[p.val.0 as usize] = as_singleton(&env.vals[dc_val.0 as usize])
                        .cloned()
                        .unwrap_or(Value::UniversalSet);
                } else {
                    env.vals[p.val.0 as usize] = Value::UniversalSet;
                }
            }
            env.globals.clear();
        }

        let mut block_diverged = false;
        for inst in &bb.insts {
            let out_c = match &inst.op {
                Op::Const(v) => singleton(v.clone()),
                Op::Copy(src) => {
                    if let Some(res) = inst.result {
                        env.val_global_origin[res.0 as usize] =
                            env.val_global_origin[src.0 as usize].clone();
                    }
                    env.vals[src.0 as usize].clone()
                }
                Op::NoValue => Value::UniversalSet,
                Op::LoadGlobal(name) => {
                    if let Some(res) = inst.result {
                        env.val_global_origin[res.0 as usize] = Some(name.clone());
                    }
                    if let Some(c) = env.globals.get(name) {
                        c.clone()
                    } else if let Some(b) = eval.env.get(name) {
                        let c = b.constraint.clone();
                        env.globals.insert(name.clone(), c.clone());
                        c
                    } else {
                        Value::UniversalSet
                    }
                }
                Op::StoreGlobal { name, value } => {
                    let vc = env.vals[value.0 as usize].clone();
                    env.globals.insert(name.clone(), vc);
                    Value::UniversalSet
                }
                Op::DefineGlobal {
                    name,
                    constraint,
                    value,
                    ..
                } => {
                    let c = constraint
                        .and_then(|cv| as_singleton(&env.vals[cv.0 as usize]).cloned())
                        .unwrap_or_else(|| env.vals[value.0 as usize].clone());
                    env.globals.insert(name.clone(), c);
                    Value::UniversalSet
                }
                Op::MakeLabelSet(s) => singleton(Value::LabelSet(Rc::new(LabelSet(s.clone())))),
                Op::MakeEnumeratedSet(items) => {
                    let mut singletons = Vec::with_capacity(items.len());
                    let mut all_const = true;
                    for item in items {
                        if let Some(v) = as_singleton(&env.vals[item.0 as usize]) {
                            singletons.push(v.clone());
                        } else {
                            all_const = false;
                            break;
                        }
                    }
                    if all_const {
                        singleton(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                            singletons,
                        ))))
                    } else {
                        Value::Nature(Nature::EnumeratedSet)
                    }
                }
                Op::MakeSeq(items) => {
                    let mut singletons = Vec::with_capacity(items.len());
                    let mut all_const = true;
                    for item in items {
                        if let Some(v) = as_singleton(&env.vals[item.0 as usize]) {
                            singletons.push(v.clone());
                        } else {
                            all_const = false;
                            break;
                        }
                    }
                    if all_const {
                        singleton(Value::Seq(Rc::from(singletons)))
                    } else {
                        let elem_cs: Vec<Value> = items
                            .iter()
                            .map(|v| env.vals[v.0 as usize].clone())
                            .collect();
                        Value::TupleShape(Rc::new(TupleShape(elem_cs)))
                    }
                }
                Op::MakeRecord(fields) => {
                    let mut rec = BTreeMap::new();
                    let mut shape_fields = BTreeMap::new();
                    let mut all_const = true;
                    for (k, v) in fields {
                        let c = env.vals[v.0 as usize].clone();
                        if let Some(val) = as_singleton(&c) {
                            rec.insert(k.clone(), val.clone());
                        } else {
                            all_const = false;
                        }
                        shape_fields.insert(k.clone(), c);
                    }
                    if all_const {
                        singleton(Value::Record(Rc::new(Record(rec))))
                    } else {
                        Value::Shape(Rc::new(Shape {
                            fields: shape_fields,
                            predicate: None,
                        }))
                    }
                }
                Op::GetField { obj, field } => {
                    let oc = &env.vals[obj.0 as usize];
                    if let Some(ov) = as_singleton(oc) {
                        match ov {
                            Value::Record(r) => {
                                r.0.get(field)
                                    .cloned()
                                    .map(singleton)
                                    .unwrap_or(Value::UniversalSet)
                            }
                            Value::StructValue(sv) => sv
                                .members
                                .get(field)
                                .cloned()
                                .map(singleton)
                                .unwrap_or(Value::UniversalSet),
                            Value::Nature(Nature::Enum(edef)) => {
                                if edef.symbols.iter().any(|s| s.as_str() == field.as_str()) {
                                    singleton(Value::EnumValue(Rc::new(EnumValue {
                                        def: edef.clone(),
                                        symbol: field.clone(),
                                    })))
                                } else {
                                    Value::UniversalSet
                                }
                            }
                            _ => Value::UniversalSet,
                        }
                    } else {
                        extract_field_from_constraint(oc, field).unwrap_or(Value::UniversalSet)
                    }
                }
                Op::Unary { op, operand } => {
                    let oc = &env.vals[operand.0 as usize];
                    match op {
                        UnaryOp::Not => {
                            if let Some(Value::Bool(b)) = as_singleton(oc) {
                                singleton(Value::Bool(!b))
                            } else {
                                Value::Nature(Nature::Bool)
                            }
                        }
                        UnaryOp::Neg => {
                            if matches!(
                                sets::extract_int_bounds(oc),
                                sets::IntBounds::Interval { .. } | sets::IntBounds::Empty
                            ) {
                                sets::int_neg_range(oc)
                            } else {
                                Value::UniversalSet
                            }
                        }
                        UnaryOp::Complement => {
                            if let Some(s) = as_singleton(oc) {
                                if sets::is_set(eval, s) {
                                    singleton(Value::ComposedSet(Rc::new(ComposedSet::Complement(
                                        s.clone(),
                                    ))))
                                } else {
                                    Value::UniversalSet
                                }
                            } else {
                                Value::UniversalSet
                            }
                        }
                        UnaryOp::CmpEq => {
                            if let Some(v) = as_singleton(oc) {
                                singleton(singleton(v.clone()))
                            } else {
                                Value::UniversalSet
                            }
                        }
                        UnaryOp::CmpNe => {
                            if let Some(v) = as_singleton(oc) {
                                singleton(Value::ComposedSet(Rc::new(ComposedSet::Complement(
                                    singleton(v.clone()),
                                ))))
                            } else {
                                Value::UniversalSet
                            }
                        }
                        UnaryOp::CmpLt | UnaryOp::CmpLe | UnaryOp::CmpGt | UnaryOp::CmpGe => {
                            if let Some(v) = as_singleton(oc) {
                                let rs = match op {
                                    UnaryOp::CmpLt => RangeSet::below(v.clone(), false),
                                    UnaryOp::CmpLe => RangeSet::below(v.clone(), true),
                                    UnaryOp::CmpGt => RangeSet::above(v.clone(), false),
                                    UnaryOp::CmpGe => RangeSet::above(v.clone(), true),
                                    _ => unreachable!(),
                                };
                                singleton(Value::RangeSet(Rc::new(rs)))
                            } else {
                                Value::Nature(Nature::RangeSet)
                            }
                        }
                        _ => Value::UniversalSet,
                    }
                }
                Op::Binary { op, left, right } => {
                    let lc = env.vals[left.0 as usize].clone();
                    let rc = env.vals[right.0 as usize].clone();
                    if matches!(
                        op,
                        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::In | BinaryOp::NotIn
                    ) {
                        check_disjoint_natures(eval, *op, &lc, &rc, inst.span);
                    }
                    match op {
                        BinaryOp::Eq | BinaryOp::Ne => {
                            if let (Some(lv), Some(rv)) = (as_singleton(&lc), as_singleton(&rc)) {
                                let eq = same(lv, rv);
                                singleton(Value::Bool(if *op == BinaryOp::Eq { eq } else { !eq }))
                            } else {
                                Value::Nature(Nature::Bool)
                            }
                        }
                        BinaryOp::In
                        | BinaryOp::NotIn
                        | BinaryOp::Lt
                        | BinaryOp::Le
                        | BinaryOp::Gt
                        | BinaryOp::Ge
                        | BinaryOp::And
                        | BinaryOp::Or => Value::Nature(Nature::Bool),
                        BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Mod => {
                            if !matches!(sets::extract_int_bounds(&lc), sets::IntBounds::NotInt)
                                && !matches!(sets::extract_int_bounds(&rc), sets::IntBounds::NotInt)
                            {
                                sets::int_binary_arith_range(*op, &lc, &rc)
                            } else {
                                Value::UniversalSet
                            }
                        }
                        BinaryOp::Union | BinaryOp::Intersect | BinaryOp::Diff => {
                            if let (Some(lv), Some(rv)) = (as_singleton(&lc), as_singleton(&rc)) {
                                if sets::is_set(eval, lv) && sets::is_set(eval, rv) {
                                    let composed = match op {
                                        BinaryOp::Union => {
                                            ComposedSet::Union(lv.clone(), rv.clone())
                                        }
                                        BinaryOp::Intersect => {
                                            ComposedSet::Intersection(lv.clone(), rv.clone())
                                        }
                                        BinaryOp::Diff => ComposedSet::Intersection(
                                            lv.clone(),
                                            Value::ComposedSet(Rc::new(ComposedSet::Complement(
                                                rv.clone(),
                                            ))),
                                        ),
                                        _ => unreachable!(),
                                    };
                                    singleton(Value::ComposedSet(Rc::new(composed)))
                                } else {
                                    Value::UniversalSet
                                }
                            } else {
                                Value::UniversalSet
                            }
                        }
                        BinaryOp::RangeHalf | BinaryOp::RangeClosed => {
                            if let (Some(lv), Some(rv)) = (as_singleton(&lc), as_singleton(&rc)) {
                                let kind = if *op == BinaryOp::RangeHalf {
                                    RangeKind::HalfOpen
                                } else {
                                    RangeKind::Closed
                                };
                                singleton(Value::RangeSet(Rc::new(RangeSet::two_bounded(
                                    lv.clone(),
                                    rv.clone(),
                                    kind,
                                ))))
                            } else {
                                Value::Nature(Nature::RangeSet)
                            }
                        }
                    }
                }
                Op::DynamicCall { callee, .. } | Op::SpreadCall { callee, .. } => {
                    let cc = &env.vals[callee.0 as usize];
                    if let Some(bound) = extract_constraint_result_bound(cc) {
                        bound
                    } else if let Some(cv) = as_singleton(cc).cloned() {
                        match cv {
                            Value::Nature(n) => Value::Nature(n),
                            Value::Computation(c) => match c.as_ref() {
                                crate::model::Computation::Native { id, .. } => {
                                    sets::native_result_space(eval, *id)
                                }
                                crate::model::Computation::Ffi(ffi) => {
                                    ffi.result_constraint.clone().unwrap_or_else(empty_set)
                                }
                                crate::model::Computation::PredicateLambda { .. } => {
                                    Value::Nature(Nature::Bool)
                                }
                                _ => match c.result_constraint() {
                                    Some(crate::model::ResultConstraint::Fixed(rc)) => rc,
                                    _ => Value::UniversalSet,
                                },
                            },
                            _ => Value::UniversalSet,
                        }
                    } else {
                        Value::UniversalSet
                    }
                }
                Op::NativeCall { id, .. } => sets::native_result_space(eval, *id),
                Op::MakeClosure {
                    origin,
                    captures,
                    param_constraints,
                    param_order,
                    result_constraint,
                    body,
                    ..
                } => {
                    let cap_names: Vec<String> = captures.iter().map(|(k, _)| k.clone()).collect();
                    let param_names: Vec<String> =
                        param_constraints.iter().map(|(k, _)| k.clone()).collect();
                    let child_caps: Vec<Value> = captures
                        .iter()
                        .map(|(_, v)| env.vals[v.0 as usize].clone())
                        .collect();
                    let child_params: Vec<Value> = param_constraints
                        .iter()
                        .map(|(_, opt_v)| {
                            opt_v
                                .and_then(|v| as_singleton(&env.vals[v.0 as usize]).cloned())
                                .unwrap_or(Value::UniversalSet)
                        })
                        .collect();
                    let child_tmpl = {
                        let mut store = eval.ir_store.borrow_mut();
                        Lowerer::lower_user_lambda_runtime(
                            &mut store,
                            *origin,
                            &cap_names,
                            &param_names,
                            param_order,
                            result_constraint.is_some(),
                            body,
                        )
                        .ok()
                        .map(|cid| {
                            let ctid = store.instance(cid).key.template;
                            store.template(ctid).clone()
                        })
                    };
                    if let Some(ctmpl) = child_tmpl {
                        pending_closures.push((ctmpl, child_caps, child_params));
                    }
                    Value::Nature(Nature::Computation)
                }
                Op::Panic { .. } | Op::TrapError { .. } => {
                    block_diverged = true;
                    break;
                }
                _ => Value::UniversalSet,
            };

            if is_empty_range(eval, &out_c) {
                if let Some(res) = inst.result {
                    env.vals[res.0 as usize] = empty_set();
                }
                block_diverged = true;
                break;
            }
            if let Some(res) = inst.result {
                env.vals[res.0 as usize] = out_c;
            }
        }

        if block_diverged {
            continue;
        }

        match &bb.term {
            Terminator::Jump { target, args } => {
                let mut next = env;
                bind_warn_edge_args(&template.blocks[target.0 as usize], args, &mut next);
                block_in_envs.entry(*target).or_default().push(next);
                block_in_args.entry(*target).or_default().push(args.clone());
            }
            Terminator::Branch {
                cond,
                then_bb,
                then_args,
                else_bb,
                else_args,
            } => {
                if let Some(Value::Bool(b)) = as_singleton(&env.vals[cond.0 as usize]) {
                    let (target, args) = if *b {
                        (*then_bb, then_args)
                    } else {
                        (*else_bb, else_args)
                    };
                    let mut next = env;
                    bind_warn_edge_args(&template.blocks[target.0 as usize], args, &mut next);
                    block_in_envs.entry(target).or_default().push(next);
                    block_in_args.entry(target).or_default().push(args.clone());
                } else {
                    let phi_cond_idx = if !bb.is_loop_header
                        && bb.insts.iter().all(|i| {
                            matches!(
                                i.op,
                                Op::StabilityPush
                                    | Op::StabilityMergeTop
                                    | Op::StabilityMergeShortCircuit { .. }
                                    | Op::Guard(crate::ir::types::GuardOp::RequireBool { .. })
                            )
                        }) {
                        bb.params.iter().position(|p| p.val == *cond)
                    } else {
                        None
                    };
                    let incoming_args = block_in_args.get(&bb_id).cloned().unwrap_or_default();

                    let refine_side =
                        |truth: bool, base: &WarnEnv, eval: &mut Evaluator| -> Option<WarnEnv> {
                            if let Some(pi) = phi_cond_idx {
                                if incoming.len() == incoming_args.len() {
                                    let mut refined = Vec::new();
                                    for (pe, pargs) in incoming.iter().zip(incoming_args.iter()) {
                                        let Some(&pred_cond) = pargs.get(pi) else {
                                            continue;
                                        };
                                        if let Some(Value::Bool(b)) =
                                            as_singleton(&pe.vals[pred_cond.0 as usize])
                                        {
                                            if *b != truth {
                                                continue;
                                            }
                                        }
                                        let mut next = pe.clone();
                                        refine_warn_condition(
                                            eval, pred_cond, truth, &def_ops, &mut next,
                                        );
                                        next.vals[cond.0 as usize] = singleton(Value::Bool(truth));
                                        if !env_has_empty_entry(&next.vals) {
                                            refined.push(next);
                                        }
                                    }
                                    return if refined.is_empty() {
                                        None
                                    } else {
                                        Some(merge_warn_envs(&refined))
                                    };
                                }
                            }
                            let mut next = base.clone();
                            refine_warn_condition(eval, *cond, truth, &def_ops, &mut next);
                            if env_has_empty_entry(&next.vals) {
                                None
                            } else {
                                Some(next)
                            }
                        };

                    if let Some(mut then_env) = refine_side(true, &env, eval) {
                        bind_warn_edge_args(
                            &template.blocks[then_bb.0 as usize],
                            then_args,
                            &mut then_env,
                        );
                        block_in_envs.entry(*then_bb).or_default().push(then_env);
                        block_in_args
                            .entry(*then_bb)
                            .or_default()
                            .push(then_args.clone());
                    }
                    if let Some(mut else_env) = refine_side(false, &env, eval) {
                        bind_warn_edge_args(
                            &template.blocks[else_bb.0 as usize],
                            else_args,
                            &mut else_env,
                        );
                        block_in_envs.entry(*else_bb).or_default().push(else_env);
                        block_in_args
                            .entry(*else_bb)
                            .or_default()
                            .push(else_args.clone());
                    }
                }
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
    }

    for (child_tmpl, child_caps, child_params) in pending_closures {
        analyze_template_warnings(eval, &child_tmpl, &child_caps, &child_params, depth - 1);
    }
}

fn extract_field_from_constraint(c: &Value, field: &str) -> Option<Value> {
    match c {
        Value::Shape(sh) => sh.fields.get(field).cloned(),
        Value::Nature(Nature::Struct(sd)) => {
            sd.try_shape().and_then(|sh| sh.fields.get(field).cloned())
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => match (
                extract_field_from_constraint(a, field),
                extract_field_from_constraint(b, field),
            ) {
                (Some(fa), Some(fb)) => Some(sets::intersect_constraints(fa, fb)),
                (Some(f), None) | (None, Some(f)) => Some(f),
                (None, None) => None,
            },
            ComposedSet::Union(a, b) => {
                let fa = extract_field_from_constraint(a, field)?;
                let fb = extract_field_from_constraint(b, field)?;
                Some(sets::union_ranges(fa, fb))
            }
            _ => None,
        },
        _ => None,
    }
}

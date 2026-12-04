use std::collections::HashMap;
use std::rc::Rc;

use crate::eval::{sets, Evaluator};
use crate::ir::lower::Lowerer;
use crate::ir::refine::compute_rpo;
use crate::ir::types::{BasicBlock, BlockId, Op, Template, TemplateId, Terminator, ValId};
use crate::model::{
    ComposedSet, Computation, DependentResult, EnumeratedSet, NativeId, Nature, RecursiveKey,
    ResultConstraint, Shape, Value,
};
use crate::syntax::ast::{BinaryOp, UnaryOp};

/// Ensures a `UserLambda` or `PredicateLambda` is lowered into `eval.ir_store` and returns
/// its canonical [`TemplateId`].
pub(crate) fn ensure_computation_template(
    eval: &Evaluator,
    comp: &Computation,
) -> Option<TemplateId> {
    match comp {
        Computation::UserLambda {
            origin,
            captures,
            param_names,
            param_order,
            result_constraint,
            body,
            ..
        } => {
            let mut store = eval.ir_store.borrow_mut();
            if let Some(tid) = store.template_for_origin(*origin) {
                return Some(tid);
            }
            let cap_names: Vec<String> = captures.iter().map(|(k, _)| k.clone()).collect();
            let iid = Lowerer::lower_user_lambda_runtime(
                &mut store,
                *origin,
                &cap_names,
                param_names,
                param_order,
                result_constraint.is_some(),
                body,
            )
            .ok()?;
            Some(store.instance(iid).key.template)
        }
        Computation::PredicateLambda {
            origin,
            captures,
            param_space,
            expr,
            ..
        } => {
            let mut store = eval.ir_store.borrow_mut();
            if let Some(tid) = store.template_for_origin(*origin) {
                return Some(tid);
            }
            let cap_names: Vec<String> = captures.iter().map(|(k, _)| k.clone()).collect();
            let param_names: Vec<String> = param_space.fields.keys().cloned().collect();
            let iid = Lowerer::lower_predicate_lambda(
                &mut store,
                *origin,
                &cap_names,
                &param_names,
                expr,
            )
            .ok()?;
            Some(store.instance(iid).key.template)
        }
        _ => None,
    }
}

/// Static knowledge tracked per SSA `ValId` during linear RPO template queries.
#[derive(Clone)]
enum KnownVal {
    Unknown,
    Value(Value),
    OriginParam,
    InterfaceOfCall,
}

fn seed_known_vals(
    eval: &Evaluator,
    template: &Template,
    captures: &[(String, Value)],
    param_space: &Shape,
) -> Vec<KnownVal> {
    let mut known = vec![KnownVal::Unknown; template.next_val as usize];
    let entry_params = &template.blocks[0].params;
    let n_caps = template.capture_names.len();
    for (i, cap_name) in template.capture_names.iter().enumerate() {
        if let Some(bp) = entry_params.get(i) {
            if let Some((_, v)) = captures.iter().find(|(k, _)| k == cap_name) {
                known[bp.val.0 as usize] = KnownVal::Value(v.clone());
            } else if let Some(b) = eval.env.globals.get(cap_name) {
                known[bp.val.0 as usize] = KnownVal::Value(b.value.clone());
            }
        }
    }
    for (j, p_name) in template.param_names.iter().enumerate() {
        if let Some(bp) = entry_params.get(n_caps + j) {
            if let Some(Value::Nature(Nature::Origin)) = param_space.fields.get(p_name) {
                known[bp.val.0 as usize] = KnownVal::OriginParam;
            }
        }
    }
    known
}

fn is_origin_known(kv: &KnownVal) -> bool {
    matches!(
        kv,
        KnownVal::OriginParam | KnownVal::Value(Value::Origin(_))
    )
}

fn is_interface_of_callee(kv: &KnownVal) -> bool {
    matches!(
        kv,
        KnownVal::Value(Value::Computation(c))
            if matches!(c.as_ref(), Computation::Native { id: NativeId::TraitsInterface, .. })
    )
}

fn is_nominal_origin_factory(kv: &KnownVal) -> bool {
    matches!(
        kv,
        KnownVal::Value(Value::Computation(c))
            if matches!(
                c.as_ref(),
                Computation::Native {
                    id: NativeId::NaturesMakeStruct
                        | NativeId::NaturesMakeEnum
                        | NativeId::TraitsMake,
                    ..
                }
            )
    )
}

// ============================================================================
// Purity (`_is_pure`)
// ============================================================================

/// Conservative purity check (`_is_pure`) backed by IR templates.
pub fn is_pure(eval: &Evaluator, v: &Value) -> bool {
    match v {
        Value::Computation(comp) => is_comp_pure(eval, comp),
        Value::Nature(_) => true,
        other => {
            if let Some(callable_trait) = &eval.registry.callable_trait {
                if let Some(impl_sv) = eval
                    .registry
                    .get_implementation(callable_trait, &other.nature())
                {
                    if let Some(invoke_fn) = impl_sv.members.get("invoke") {
                        return is_pure(eval, invoke_fn);
                    }
                }
            }
            false
        }
    }
}

pub fn is_comp_pure(eval: &Evaluator, comp: &Computation) -> bool {
    let mut visited = Vec::new();
    is_comp_pure_inner(eval, comp, &mut visited)
}

fn is_comp_pure_inner(
    eval: &Evaluator,
    comp: &Computation,
    visited: &mut Vec<RecursiveKey>,
) -> bool {
    match comp {
        Computation::Native { id, .. } => id.is_pure(),
        Computation::Ffi(ffi) => ffi.is_pure,
        Computation::RecursiveKnot { key, .. } => {
            if visited
                .iter()
                .any(|k| crate::model::same::same_recursive_key(k, key))
            {
                return true;
            }
            let Some(resolved) = comp.try_target() else {
                return false;
            };
            visited.push(key.clone());
            let ok = is_comp_pure_inner(eval, &resolved, visited);
            visited.pop();
            ok
        }
        Computation::UserLambda {
            captures,
            param_space,
            ..
        }
        | Computation::PredicateLambda {
            captures,
            param_space,
            ..
        } => {
            let Some(tid) = ensure_computation_template(eval, comp) else {
                return false;
            };
            let scan = {
                let store = eval.ir_store.borrow();
                let template = store.template(tid);
                scan_template_purity(eval, template, captures, param_space)
            };
            if !scan.ok {
                return false;
            }
            for callee in scan.deferred_callees {
                if !is_callee_value_pure(eval, &callee, visited) {
                    return false;
                }
            }
            for (def, cap_map) in scan.deferred_mutuals {
                if !mutual_def_is_pure(eval, &def, &cap_map, param_space, visited) {
                    return false;
                }
            }
            true
        }
    }
}

fn is_callee_value_pure(eval: &Evaluator, v: &Value, visited: &mut Vec<RecursiveKey>) -> bool {
    match v {
        Value::Computation(c) => is_comp_pure_inner(eval, c, visited),
        Value::Nature(_) => true,
        _ => false,
    }
}

type DeferredMutual = (Rc<crate::syntax::ast::MutualDef>, Vec<(String, Value)>);

struct PurityScanResult {
    ok: bool,
    deferred_callees: Vec<Value>,
    deferred_mutuals: Vec<DeferredMutual>,
}

impl PurityScanResult {
    fn impure() -> Self {
        Self {
            ok: false,
            deferred_callees: Vec::new(),
            deferred_mutuals: Vec::new(),
        }
    }
}

fn scan_template_purity(
    eval: &Evaluator,
    template: &Template,
    captures: &[(String, Value)],
    param_space: &Shape,
) -> PurityScanResult {
    let mut known = seed_known_vals(eval, template, captures, param_space);
    let rpo = compute_rpo(&template.blocks);
    let mut deferred_callees = Vec::new();
    let mut deferred_mutuals = Vec::new();

    for bb_id in rpo {
        let bb = &template.blocks[bb_id.0 as usize];
        for inst in &bb.insts {
            match &inst.op {
                Op::Const(v) => {
                    if let Some(res) = inst.result {
                        known[res.0 as usize] = KnownVal::Value(v.clone());
                    }
                }
                Op::Copy(src) => {
                    if let Some(res) = inst.result {
                        known[res.0 as usize] = known[src.0 as usize].clone();
                    }
                }
                Op::LoadGlobal(name) => {
                    if let Some(res) = inst.result {
                        if let Some(b) = eval.env.globals.get(name) {
                            known[res.0 as usize] = KnownVal::Value(b.value.clone());
                        }
                    }
                }
                Op::ImplTrait { .. }
                | Op::DefineGlobal { .. }
                | Op::StoreGlobal { .. }
                | Op::CheckGlobalMut { .. } => {
                    return PurityScanResult::impure();
                }
                Op::NativeCall { id, .. } => {
                    if !id.is_pure() {
                        return PurityScanResult::impure();
                    }
                    if matches!(id, NativeId::TraitsInterface) {
                        if let Some(res) = inst.result {
                            known[res.0 as usize] = KnownVal::InterfaceOfCall;
                        }
                    }
                }
                Op::DirectCall { instance, .. } => {
                    let store = eval.ir_store.borrow();
                    if !store.instance(*instance).summary.is_pure {
                        return PurityScanResult::impure();
                    }
                }
                Op::DynamicCall { callee, named, .. } => {
                    let ck = &known[callee.0 as usize];
                    if matches!(ck, KnownVal::InterfaceOfCall) {
                        // Curried `_interface_of(T)(N)` is pure.
                    } else if is_interface_of_callee(ck) {
                        if let Some(res) = inst.result {
                            known[res.0 as usize] = KnownVal::InterfaceOfCall;
                        }
                    } else if is_nominal_origin_factory(ck) {
                        let has_origin = named
                            .iter()
                            .find(|(k, _)| k == "origin")
                            .is_some_and(|(_, ov)| is_origin_known(&known[ov.0 as usize]));
                        if !has_origin {
                            return PurityScanResult::impure();
                        }
                    } else if let KnownVal::Value(tv) = ck {
                        deferred_callees.push(tv.clone());
                    } else {
                        return PurityScanResult::impure();
                    }
                }
                Op::SpreadCall { callee, .. } => {
                    let ck = &known[callee.0 as usize];
                    if matches!(ck, KnownVal::InterfaceOfCall) {
                        // Curried `_interface_of(T)(N)` is pure.
                    } else if let KnownVal::Value(tv) = ck {
                        deferred_callees.push(tv.clone());
                    } else {
                        return PurityScanResult::impure();
                    }
                }
                Op::MakeMutual {
                    def,
                    captures: mut_caps,
                    ..
                } => {
                    let mut cap_vec = Vec::new();
                    for (name, v) in mut_caps {
                        if let KnownVal::Value(val) = &known[v.0 as usize] {
                            cap_vec.push((name.clone(), val.clone()));
                        }
                    }
                    deferred_mutuals.push((def.clone(), cap_vec));
                }
                _ => {}
            }
        }
    }

    PurityScanResult {
        ok: true,
        deferred_callees,
        deferred_mutuals,
    }
}

fn mutual_def_is_pure(
    eval: &Evaluator,
    def: &crate::syntax::ast::MutualDef,
    captures: &[(String, Value)],
    param_space: &Shape,
    visited: &mut Vec<RecursiveKey>,
) -> bool {
    let cap_names: Vec<String> = captures.iter().map(|(k, _)| k.clone()).collect();
    let param_names: Vec<String> = param_space.fields.keys().cloned().collect();
    let check_expr = |expr: &crate::syntax::ast::Expr, visited: &mut Vec<RecursiveKey>| -> bool {
        let tid = {
            let mut store = eval.ir_store.borrow_mut();
            let Ok(tid) = Lowerer::lower_expr_uncached(&mut store, &cap_names, &param_names, expr)
            else {
                return false;
            };
            tid
        };
        let scan = {
            let store = eval.ir_store.borrow();
            scan_template_purity(eval, store.template(tid), captures, param_space)
        };
        if !scan.ok {
            return false;
        }
        for c in scan.deferred_callees {
            if !is_callee_value_pure(eval, &c, visited) {
                return false;
            }
        }
        for (m, mcaps) in scan.deferred_mutuals {
            if !mutual_def_is_pure(eval, &m, &mcaps, param_space, visited) {
                return false;
            }
        }
        true
    };
    for entry in &def.entries {
        if let Some(c) = &entry.constraint {
            if !check_expr(c, visited) {
                return false;
            }
        }
        if !check_expr(&entry.value, visited) {
            return false;
        }
    }
    true
}

// ============================================================================
// Termination (`_is_terminating`)
// ============================================================================

/// Conservative termination check (`_is_terminating`) backed by IR templates.
pub fn is_terminating(eval: &Evaluator, v: &Value) -> bool {
    if matches!(v, Value::Nature(Nature::Nature)) {
        return true;
    }
    let Value::Computation(comp) = v else {
        return false;
    };
    match comp.as_ref() {
        Computation::Native { id, .. } => id.is_terminating(),
        Computation::Ffi(ffi) => ffi.is_terminating,
        Computation::RecursiveKnot { .. } => false,
        Computation::PredicateLambda {
            captures,
            param_space,
            ..
        } => {
            let Some(tid) = ensure_computation_template(eval, comp) else {
                return false;
            };
            template_is_terminating(eval, tid, captures, param_space)
        }
        Computation::UserLambda {
            captures,
            param_space,
            result_constraint,
            ..
        } => {
            let Some(tid) = ensure_computation_template(eval, comp) else {
                return false;
            };
            template_is_terminating(eval, tid, captures, param_space)
                && match result_constraint {
                    Some(ResultConstraint::Fixed(set)) => {
                        sets::is_set_belongs_terminating(eval, set)
                    }
                    Some(ResultConstraint::Dependent(result)) => {
                        dependent_result_is_terminating(eval, result, param_space)
                    }
                    None => true,
                }
        }
    }
}

fn dependent_result_is_terminating(
    eval: &Evaluator,
    result: &DependentResult,
    space: &Shape,
) -> bool {
    if let Some(name) = result.direct_parameter() {
        return match space.fields.get(name) {
            Some(Value::Nature(Nature::Nature)) => true,
            Some(Value::EnumeratedSet(values)) => values
                .0
                .iter()
                .all(|set| sets::is_set(eval, set) && sets::is_set_belongs_terminating(eval, set)),
            _ => false,
        };
    }
    let Some(tid) = ensure_computation_template(eval, &result.computation) else {
        return false;
    };
    let returns_enum_set = {
        let store = eval.ir_store.borrow();
        template_returns_enumerated_set(store.template(tid))
    };
    returns_enum_set && is_terminating(eval, &Value::Computation(result.computation.clone()))
}

fn template_returns_enumerated_set(template: &Template) -> bool {
    let mut is_enum_set = vec![false; template.next_val as usize];
    for bb in &template.blocks {
        for inst in &bb.insts {
            if let Some(res) = inst.result {
                match &inst.op {
                    Op::MakeEnumeratedSet(_) | Op::Const(Value::EnumeratedSet(_)) => {
                        is_enum_set[res.0 as usize] = true;
                    }
                    Op::Copy(src) => {
                        is_enum_set[res.0 as usize] = is_enum_set[src.0 as usize];
                    }
                    _ => {}
                }
            }
        }
    }
    let mut saw_return = false;
    for bb in &template.blocks {
        if let Terminator::Return(opt_v) = &bb.term {
            saw_return = true;
            match opt_v {
                Some(v) if is_enum_set[v.0 as usize] => {}
                _ => return false,
            }
        }
    }
    saw_return
}

fn is_known_int_constraint(c: &Value) -> bool {
    match c {
        Value::Nature(Nature::Int) => true,
        Value::RangeSet(rs) => matches!(rs.bound_nature(), Nature::Int),
        Value::EnumeratedSet(es) => es.0.iter().all(|v| matches!(v, Value::Int(_))),
        Value::PredicateSet(ps) => is_known_int_constraint(ps.domain()),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) => is_known_int_constraint(a) && is_known_int_constraint(b),
            ComposedSet::Intersection(a, b) => {
                is_known_int_constraint(a) || is_known_int_constraint(b)
            }
            ComposedSet::Complement(_) => false,
        },
        _ => false,
    }
}

fn template_is_terminating(
    eval: &Evaluator,
    tid: TemplateId,
    captures: &[(String, Value)],
    param_space: &Shape,
) -> bool {
    let (ok, deferred_callees) = {
        let store = eval.ir_store.borrow();
        let template = store.template(tid);
        scan_template_termination(eval, template, captures, param_space)
    };
    if !ok {
        return false;
    }
    for callee in deferred_callees {
        if !is_terminating(eval, &callee) {
            return false;
        }
    }
    true
}

fn has_cfg_back_edge(blocks: &[BasicBlock], rpo: &[BlockId]) -> bool {
    let mut rpo_pos = HashMap::with_capacity(rpo.len());
    for (idx, bb_id) in rpo.iter().enumerate() {
        rpo_pos.insert(*bb_id, idx);
    }
    for &bb_id in rpo {
        let bb = &blocks[bb_id.0 as usize];
        if bb.is_loop_header {
            return true;
        }
        let my_pos = rpo_pos[&bb_id];
        match &bb.term {
            Terminator::Jump { target, .. } => {
                if rpo_pos.get(target).is_some_and(|&tp| tp <= my_pos) {
                    return true;
                }
            }
            Terminator::Branch {
                then_bb, else_bb, ..
            } => {
                if rpo_pos.get(then_bb).is_some_and(|&tp| tp <= my_pos)
                    || rpo_pos.get(else_bb).is_some_and(|&tp| tp <= my_pos)
                {
                    return true;
                }
            }
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
    }
    false
}

fn scan_template_termination(
    eval: &Evaluator,
    template: &Template,
    captures: &[(String, Value)],
    param_space: &Shape,
) -> (bool, Vec<Value>) {
    let rpo = compute_rpo(&template.blocks);
    if has_cfg_back_edge(&template.blocks, &rpo) {
        return (false, Vec::new());
    }

    let mut known = seed_known_vals(eval, template, captures, param_space);
    let mut known_int = vec![false; template.next_val as usize];
    let entry_params = &template.blocks[0].params;
    let n_caps = template.capture_names.len();
    for (i, cap_name) in template.capture_names.iter().enumerate() {
        if let Some(bp) = entry_params.get(i) {
            let is_int = captures
                .iter()
                .find(|(k, _)| k == cap_name)
                .map(|(_, v)| v)
                .or_else(|| eval.env.globals.get(cap_name).map(|b| &b.value))
                .is_some_and(|v| matches!(v, Value::Int(_)));
            known_int[bp.val.0 as usize] = is_int;
        }
    }
    for (j, p_name) in template.param_names.iter().enumerate() {
        if let Some(bp) = entry_params.get(n_caps + j) {
            if let Some(c) = param_space.fields.get(p_name) {
                known_int[bp.val.0 as usize] = is_known_int_constraint(c);
            }
        }
    }

    let mut deferred_callees = Vec::new();
    for bb_id in rpo {
        let bb = &template.blocks[bb_id.0 as usize];
        for inst in &bb.insts {
            match &inst.op {
                Op::Const(v) => {
                    if let Some(res) = inst.result {
                        if matches!(v, Value::Int(_)) {
                            known_int[res.0 as usize] = true;
                        }
                        known[res.0 as usize] = KnownVal::Value(v.clone());
                    }
                }
                Op::Copy(src) => {
                    if let Some(res) = inst.result {
                        known[res.0 as usize] = known[src.0 as usize].clone();
                        known_int[res.0 as usize] = known_int[src.0 as usize];
                    }
                }
                Op::LoadGlobal(name) => {
                    if let Some(res) = inst.result {
                        if let Some(b) = eval.env.globals.get(name) {
                            if matches!(b.value, Value::Int(_)) {
                                known_int[res.0 as usize] = true;
                            }
                            known[res.0 as usize] = KnownVal::Value(b.value.clone());
                        }
                    }
                }
                Op::Unary {
                    op: UnaryOp::Deref, ..
                }
                | Op::ImplTrait { .. }
                | Op::MakeMutual { .. }
                | Op::EnumStart { .. }
                | Op::EnumLive { .. }
                | Op::EnumRead { .. }
                | Op::EnumNext { .. } => {
                    return (false, Vec::new());
                }
                Op::Unary {
                    op: UnaryOp::Neg,
                    operand,
                } => {
                    if let Some(res) = inst.result {
                        known_int[res.0 as usize] = known_int[operand.0 as usize];
                    }
                }
                Op::Index { .. } => {
                    if eval.registry.indexable_trait.is_some() {
                        return (false, Vec::new());
                    }
                }
                Op::Binary { op, left, right } => {
                    if matches!(op, BinaryOp::In | BinaryOp::NotIn) {
                        return (false, Vec::new());
                    }
                    if matches!(op, BinaryOp::Add | BinaryOp::Sub) {
                        let trait_opt = if *op == BinaryOp::Add {
                            &eval.registry.add_trait
                        } else {
                            &eval.registry.sub_trait
                        };
                        if trait_opt.is_some() && !known_int[left.0 as usize] {
                            return (false, Vec::new());
                        }
                    }
                    if matches!(
                        op,
                        BinaryOp::Add
                            | BinaryOp::Sub
                            | BinaryOp::Mul
                            | BinaryOp::Div
                            | BinaryOp::Mod
                    ) {
                        if let Some(res) = inst.result {
                            known_int[res.0 as usize] =
                                known_int[left.0 as usize] && known_int[right.0 as usize];
                        }
                    }
                }
                Op::NativeCall { id, .. } => {
                    if !id.is_terminating() {
                        return (false, Vec::new());
                    }
                }
                Op::DirectCall { instance, .. } => {
                    let store = eval.ir_store.borrow();
                    if !store.instance(*instance).summary.is_terminating {
                        return (false, Vec::new());
                    }
                }
                Op::DynamicCall { callee, .. } | Op::SpreadCall { callee, .. } => {
                    if let KnownVal::Value(tv) = &known[callee.0 as usize] {
                        deferred_callees.push(tv.clone());
                    } else {
                        return (false, Vec::new());
                    }
                }
                _ => {}
            }
        }
    }

    (true, deferred_callees)
}

// ============================================================================
// Value-producer classification (`classify_value_producer`, `is_predicate`, etc.)
// ============================================================================

fn constraint_implies_value_producer(c: &Value) -> bool {
    match c {
        Value::Signature(sig) => sig.result.is_some(),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                constraint_implies_value_producer(a) || constraint_implies_value_producer(b)
            }
            _ => false,
        },
        _ => false,
    }
}

pub(crate) fn extract_constraint_result_bound(c: &Value) -> Option<Value> {
    match c {
        Value::Signature(sig) => sig
            .result
            .as_ref()
            .and_then(ResultConstraint::fixed)
            .cloned(),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => match (
                extract_constraint_result_bound(a),
                extract_constraint_result_bound(b),
            ) {
                (Some(ra), Some(rb)) => Some(sets::intersect_constraints(ra, rb)),
                (Some(r), None) | (None, Some(r)) => Some(r),
                (None, None) => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// Checks whether a value is definitively a value producer (`Some(true)`), definitively NOT
/// a value producer (`Some(false)`), or undecided (`None`).
pub fn classify_value_producer(eval: &Evaluator, v: &Value) -> Option<bool> {
    let mut visited = Vec::new();
    classify_value_producer_inner(eval, v, &mut visited)
}

pub fn is_value_producer(eval: &Evaluator, v: &Value) -> bool {
    classify_value_producer(eval, v) == Some(true)
}

pub fn is_range_producer(eval: &Evaluator, v: &Value) -> bool {
    is_pure(eval, v) && is_value_producer(eval, v)
}

pub fn is_predicate(eval: &mut Evaluator, v: &Value) -> bool {
    if !is_range_producer(eval, v) {
        return false;
    }
    let Value::Computation(comp) = v else {
        return false;
    };
    let Some(comp_ps) = comp.try_param_space() else {
        return false;
    };
    let ps = Value::Shape(comp_ps);
    let Ok(range) = lambda_result_space(eval, comp, &ps, None) else {
        return false;
    };
    let bool_set = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
        Value::Bool(true),
        Value::Bool(false),
    ])));
    matches!(
        sets::try_subset(eval, &range, &bool_set, eval.config.proof_budget, None),
        Ok(Some(true))
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VpStatus {
    Unset,
    DefiniteValue,
    Undecided,
    DefiniteNoValue,
}

impl VpStatus {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (VpStatus::Unset, x) | (x, VpStatus::Unset) => x,
            (VpStatus::DefiniteNoValue, _) | (_, VpStatus::DefiniteNoValue) => {
                VpStatus::DefiniteNoValue
            }
            (VpStatus::Undecided, _) | (_, VpStatus::Undecided) => VpStatus::Undecided,
            (VpStatus::DefiniteValue, VpStatus::DefiniteValue) => VpStatus::DefiniteValue,
        }
    }
}

fn classify_value_producer_inner(
    eval: &Evaluator,
    v: &Value,
    visited: &mut Vec<RecursiveKey>,
) -> Option<bool> {
    match v {
        Value::Computation(comp) => match comp.as_ref() {
            Computation::Native { id, .. } => Some(id.is_value_producer()),
            Computation::Ffi(ffi) => Some(ffi.result_constraint.is_some()),
            Computation::PredicateLambda { .. } => Some(true),
            Computation::RecursiveKnot { key, .. } => {
                if let Some(dc) = comp.declared_constraint() {
                    if constraint_implies_value_producer(&dc) {
                        return Some(true);
                    }
                }
                if visited
                    .iter()
                    .any(|k| crate::model::same::same_recursive_key(k, key))
                {
                    return Some(true);
                }
                let resolved = comp.try_target()?;
                visited.push(key.clone());
                let res =
                    classify_value_producer_inner(eval, &Value::Computation(resolved), visited);
                visited.pop();
                res
            }
            Computation::UserLambda {
                captures,
                param_space,
                ..
            } => {
                let tid = ensure_computation_template(eval, comp)?;
                let template = eval.ir_store.borrow().template(tid).clone();
                classify_template_value_producer(eval, &template, captures, param_space, visited)
            }
        },
        Value::Nature(_) => Some(true),
        other => {
            if let Some(callable_trait) = &eval.registry.callable_trait {
                if let Some(impl_sv) = eval
                    .registry
                    .get_implementation(callable_trait, &other.nature())
                {
                    if let Some(invoke_fn) = impl_sv.members.get("invoke") {
                        return classify_value_producer_inner(eval, invoke_fn, visited);
                    }
                }
            }
            None
        }
    }
}

fn classify_template_value_producer(
    eval: &Evaluator,
    template: &Template,
    captures: &[(String, Value)],
    param_space: &Shape,
    visited: &mut Vec<RecursiveKey>,
) -> Option<bool> {
    let rpo = compute_rpo(&template.blocks);
    let mut known = seed_known_vals(eval, template, captures, param_space);
    let mut status = vec![VpStatus::Unset; template.next_val as usize];

    for bp in &template.blocks[0].params {
        status[bp.val.0 as usize] = VpStatus::DefiniteValue;
    }

    // Small fixed-point loop over RPO to propagate phi (`BlockParam`) statuses.
    for _ in 0..8 {
        let mut changed = false;
        for &bb_id in &rpo {
            let bb = &template.blocks[bb_id.0 as usize];
            for inst in &bb.insts {
                let next_st = match &inst.op {
                    Op::Const(v) => {
                        if let Some(res) = inst.result {
                            known[res.0 as usize] = KnownVal::Value(v.clone());
                        }
                        Some(VpStatus::DefiniteValue)
                    }
                    Op::Copy(src) => {
                        if let Some(res) = inst.result {
                            known[res.0 as usize] = known[src.0 as usize].clone();
                        }
                        Some(status[src.0 as usize])
                    }
                    Op::LoadGlobal(name) => {
                        if let Some(res) = inst.result {
                            if let Some(b) = eval.env.globals.get(name) {
                                known[res.0 as usize] = KnownVal::Value(b.value.clone());
                            }
                        }
                        Some(VpStatus::DefiniteValue)
                    }
                    Op::NoValue => Some(VpStatus::DefiniteNoValue),
                    Op::NativeCall { id, .. } => Some(if id.is_value_producer() {
                        VpStatus::DefiniteValue
                    } else {
                        VpStatus::DefiniteNoValue
                    }),
                    Op::DirectCall { instance, .. } => {
                        let pv = eval
                            .ir_store
                            .borrow()
                            .instance(*instance)
                            .summary
                            .produces_value;
                        Some(if pv {
                            VpStatus::DefiniteValue
                        } else {
                            VpStatus::Undecided
                        })
                    }
                    Op::DynamicCall { callee, .. } | Op::SpreadCall { callee, .. } => {
                        let st = match &known[callee.0 as usize] {
                            KnownVal::Value(tv) => {
                                match classify_value_producer_inner(eval, tv, visited) {
                                    Some(true) => VpStatus::DefiniteValue,
                                    Some(false) => VpStatus::DefiniteNoValue,
                                    None => VpStatus::Undecided,
                                }
                            }
                            _ => VpStatus::Undecided,
                        };
                        Some(st)
                    }
                    Op::Guard(crate::ir::types::GuardOp::Value { val }) => {
                        if status[val.0 as usize] != VpStatus::DefiniteValue {
                            status[val.0 as usize] = VpStatus::DefiniteValue;
                            changed = true;
                        }
                        None
                    }
                    _ => inst.result.map(|_| VpStatus::DefiniteValue),
                };
                if let (Some(res), Some(st)) = (inst.result, next_st) {
                    let merged = status[res.0 as usize].join(st);
                    if merged != status[res.0 as usize] {
                        status[res.0 as usize] = merged;
                        changed = true;
                    }
                }
            }
            let propagate_edge =
                |target: BlockId, args: &[ValId], status: &mut [VpStatus]| -> bool {
                    let mut edge_changed = false;
                    let tbb = &template.blocks[target.0 as usize];
                    for (bp, arg) in tbb.params.iter().zip(args.iter()) {
                        let merged = status[bp.val.0 as usize].join(status[arg.0 as usize]);
                        if merged != status[bp.val.0 as usize] {
                            status[bp.val.0 as usize] = merged;
                            edge_changed = true;
                        }
                    }
                    edge_changed
                };
            match &bb.term {
                Terminator::Jump { target, args } => {
                    if propagate_edge(*target, args, &mut status) {
                        changed = true;
                    }
                }
                Terminator::Branch {
                    then_bb,
                    then_args,
                    else_bb,
                    else_args,
                    ..
                } => {
                    if propagate_edge(*then_bb, then_args, &mut status) {
                        changed = true;
                    }
                    if propagate_edge(*else_bb, else_args, &mut status) {
                        changed = true;
                    }
                }
                Terminator::Return(_) | Terminator::Unreachable => {}
            }
        }
        if !changed {
            break;
        }
    }

    let mut saw_return = false;
    let mut all_definite_value = true;
    for &bb_id in &rpo {
        if let Terminator::Return(opt_v) = &template.blocks[bb_id.0 as usize].term {
            saw_return = true;
            match opt_v {
                None => return Some(false),
                Some(v) => match status[v.0 as usize] {
                    VpStatus::DefiniteNoValue => return Some(false),
                    VpStatus::DefiniteValue => {}
                    VpStatus::Undecided | VpStatus::Unset => all_definite_value = false,
                },
            }
        }
    }
    if saw_return && all_definite_value {
        Some(true)
    } else {
        None
    }
}

// ============================================================================
// Enumeration finiteness (`normal_belonging_over`)
// ============================================================================

/// A finiteness certificate for a filter needs normal completion, including
/// the Boolean check. Termination alone also admits panic and error.
pub(crate) fn normal_belonging_over(eval: &Evaluator, test: &Value, candidates: &Value) -> bool {
    normally_belongs(eval, test, candidates, 24)
}

fn candidate_nature(range: &Value) -> Option<Nature> {
    match range {
        Value::Nature(nature) => Some(nature.clone()),
        Value::RangeSet(range) => Some(range.bound_nature()),
        Value::EnumeratedSet(values) => {
            let nature = values.0.first()?.nature();
            values
                .0
                .iter()
                .all(|value| crate::model::same_nature(&nature, &value.nature()))
                .then_some(nature)
        }
        Value::PredicateSet(set) => candidate_nature(set.domain()),
        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Intersection(a, b) => candidate_nature(a).or_else(|| candidate_nature(b)),
            ComposedSet::Union(a, b) => {
                let a = candidate_nature(a)?;
                crate::model::same_nature(&a, &candidate_nature(b)?).then_some(a)
            }
            _ => None,
        },
        _ => None,
    }
}

fn singleton_value(range: &Value) -> Option<&Value> {
    if let Value::EnumeratedSet(es) = range {
        if es.0.len() == 1 {
            return Some(&es.0[0]);
        }
    }
    None
}

fn normally_belongs(eval: &Evaluator, test: &Value, candidates: &Value, budget: usize) -> bool {
    if candidates.is_empty_enumerated_set() {
        return true;
    }
    let Some(budget) = budget.checked_sub(1) else {
        return false;
    };
    match test {
        Value::UniversalSet
        | Value::Nature(_)
        | Value::Trait(_)
        | Value::EnumeratedSet(_)
        | Value::LabelSet(_) => true,
        Value::RangeSet(range) => sets::is_orderable_nature(eval, &range.bound_nature()),
        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Union(a, b) | ComposedSet::Intersection(a, b) => {
                normally_belongs(eval, a, candidates, budget)
                    && normally_belongs(eval, b, candidates, budget)
            }
            ComposedSet::Complement(set) => normally_belongs(eval, set, candidates, budget),
        },
        Value::TupleShape(shape) => shape
            .0
            .iter()
            .all(|constraint| normally_belongs(eval, constraint, &Value::UniversalSet, budget)),
        Value::SeqOfSet(set) => normally_belongs(eval, &set.0, &Value::UniversalSet, budget),
        Value::PredicateSet(set) => {
            normally_belongs(eval, set.domain(), candidates, budget)
                && set.shape.predicate.as_ref().is_some_and(|predicate| {
                    let mut fields = set.shape.fields.clone();
                    if crate::model::same(candidates, set.domain())
                        || candidate_nature(candidates)
                            .zip(candidate_nature(set.domain()))
                            .is_some_and(|(a, b)| crate::model::same_nature(&a, &b))
                    {
                        fields.insert(set.field_name().to_owned(), candidates.clone());
                    }
                    normal_predicate(eval, predicate, &fields, budget)
                })
        }
        Value::Shape(shape) => {
            shape
                .fields
                .values()
                .all(|constraint| normally_belongs(eval, constraint, &Value::UniversalSet, budget))
                && shape.predicate.as_ref().is_none_or(|predicate| {
                    normal_predicate(eval, predicate, &shape.fields, budget)
                })
        }
        _ => false,
    }
}

fn normal_predicate(
    eval: &Evaluator,
    predicate: &Computation,
    args: &std::collections::BTreeMap<String, Value>,
    budget: usize,
) -> bool {
    let Computation::PredicateLambda { captures, .. } = predicate else {
        return false;
    };
    let Some(tid) = ensure_computation_template(eval, predicate) else {
        return false;
    };
    let template = eval.ir_store.borrow().template(tid).clone();
    let arg_map: HashMap<String, Value> =
        args.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    template_normally_yields(eval, &template, captures, &arg_map, budget)
        .is_some_and(|range| matches!(candidate_nature(&range), Some(Nature::Bool)))
}

fn range_satisfies_constraint(range: &Value, constraint: &Value) -> bool {
    match constraint {
        Value::UniversalSet => true,
        Value::Nature(expected) => candidate_nature(range)
            .is_some_and(|actual| crate::model::same_nature(&actual, expected)),
        _ => crate::model::same(range, constraint),
    }
}

fn is_total_normal_native(id: NativeId) -> bool {
    matches!(
        id,
        NativeId::UnicodeIsXidStart
            | NativeId::UnicodeIsXidContinue
            | NativeId::UnicodeIsWhitespace
            | NativeId::UnicodeIsAlphabetic
            | NativeId::UnicodeIsNumeric
            | NativeId::UnicodeIsLowercase
            | NativeId::UnicodeIsUppercase
            | NativeId::UnicodeIsControl
            | NativeId::CharCodePoint
            | NativeId::ValuesSame
            | NativeId::NaturesNatureOf
            | NativeId::NaturesNatureKind
            | NativeId::StrLen
            | NativeId::SeqLen
            | NativeId::LabelsName
            | NativeId::RecordsLabels
            | NativeId::RecordsHas
            | NativeId::MathIntLe
            | NativeId::MathCharLe
            | NativeId::MathStringLe
            | NativeId::MathIntAdd
            | NativeId::MathIntSub
            | NativeId::MathIntMul
            | NativeId::MathIntNeg
    )
}

fn template_normally_yields(
    eval: &Evaluator,
    template: &Template,
    captures: &[(String, Value)],
    args: &HashMap<String, Value>,
    budget: usize,
) -> Option<Value> {
    let budget = budget.checked_sub(1)?;
    let rpo = compute_rpo(&template.blocks);
    if has_cfg_back_edge(&template.blocks, &rpo) {
        return None;
    }

    let mut val_range: Vec<Option<Value>> = vec![None; template.next_val as usize];
    let entry_params = &template.blocks[0].params;
    let n_caps = template.capture_names.len();
    for (i, cap_name) in template.capture_names.iter().enumerate() {
        if let Some(bp) = entry_params.get(i) {
            if let Some((_, v)) = captures.iter().find(|(k, _)| k == cap_name) {
                val_range[bp.val.0 as usize] = Some(Value::EnumeratedSet(Rc::new(EnumeratedSet(
                    vec![v.clone()],
                ))));
            } else if let Some(b) = eval.env.globals.get(cap_name) {
                val_range[bp.val.0 as usize] =
                    Some(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![b
                        .value
                        .clone()]))));
            }
        }
    }
    for (j, p_name) in template.param_names.iter().enumerate() {
        if let Some(bp) = entry_params.get(n_caps + j) {
            if let Some(c) = args.get(p_name) {
                val_range[bp.val.0 as usize] = Some(c.clone());
            }
        }
    }

    let mut reachable = vec![false; template.blocks.len()];
    reachable[0] = true;
    let mut return_range: Option<Value> = None;

    let is_bool = |range: &Value| matches!(candidate_nature(range), Some(Nature::Bool));
    let is_int = |range: &Value| matches!(candidate_nature(range), Some(Nature::Int));

    for &bb_id in &rpo {
        if !reachable[bb_id.0 as usize] {
            continue;
        }
        let bb = &template.blocks[bb_id.0 as usize];
        for inst in &bb.insts {
            match &inst.op {
                Op::Const(v) => {
                    if let Some(res) = inst.result {
                        val_range[res.0 as usize] = Some(Value::EnumeratedSet(Rc::new(
                            EnumeratedSet(vec![v.clone()]),
                        )));
                    }
                }
                Op::Copy(src) => {
                    if let Some(res) = inst.result {
                        val_range[res.0 as usize] = val_range[src.0 as usize].clone();
                    }
                }
                Op::LoadGlobal(name) => {
                    let b = eval.env.globals.get(name)?;
                    if let Some(res) = inst.result {
                        val_range[res.0 as usize] =
                            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![b
                                .value
                                .clone()]))));
                    }
                }
                Op::Unary { op, operand } => {
                    let r = val_range[operand.0 as usize].as_ref()?;
                    let out = match op {
                        UnaryOp::Not => {
                            if !is_bool(r) {
                                return None;
                            }
                            if let Some(Value::Bool(b)) = singleton_value(r) {
                                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(!b)])))
                            } else {
                                Value::Nature(Nature::Bool)
                            }
                        }
                        UnaryOp::Neg => {
                            if !is_int(r) {
                                return None;
                            }
                            sets::int_neg_range(r)
                        }
                        _ => return None,
                    };
                    if let Some(res) = inst.result {
                        val_range[res.0 as usize] = Some(out);
                    }
                }
                Op::Binary { op, left, right } => {
                    let lr = val_range[left.0 as usize].as_ref()?;
                    let rr = val_range[right.0 as usize].as_ref()?;
                    let out = match op {
                        BinaryOp::Eq | BinaryOp::Ne => {
                            if let (Some(lv), Some(rv)) = (singleton_value(lr), singleton_value(rr))
                            {
                                let eq = crate::model::same(lv, rv);
                                let ans = if *op == BinaryOp::Eq { eq } else { !eq };
                                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(ans)])))
                            } else {
                                Value::Nature(Nature::Bool)
                            }
                        }
                        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                            let nat = candidate_nature(lr)?;
                            if !crate::model::same_nature(&nat, &candidate_nature(rr)?)
                                || !sets::is_orderable_nature(eval, &nat)
                            {
                                return None;
                            }
                            Value::Nature(Nature::Bool)
                        }
                        BinaryOp::In | BinaryOp::NotIn => {
                            let set = singleton_value(rr)?;
                            if !normally_belongs(eval, set, lr, budget) {
                                return None;
                            }
                            Value::Nature(Nature::Bool)
                        }
                        BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Mod => {
                            if !is_int(lr) || !is_int(rr) {
                                return None;
                            }
                            if matches!(op, BinaryOp::Div | BinaryOp::Mod)
                                && !matches!(singleton_value(rr), Some(Value::Int(v)) if !v.is_zero())
                            {
                                return None;
                            }
                            sets::int_binary_arith_range(*op, lr, rr)
                        }
                        _ => return None,
                    };
                    if let Some(res) = inst.result {
                        val_range[res.0 as usize] = Some(out);
                    }
                }
                Op::DynamicCall {
                    callee,
                    unnamed,
                    named,
                    ..
                } => {
                    let callee_r = val_range[callee.0 as usize].as_ref()?;
                    let Value::Computation(comp) = singleton_value(callee_r)? else {
                        return None;
                    };
                    let out =
                        normally_yields_ir_call(eval, comp, unnamed, named, &val_range, budget)?;
                    if let Some(res) = inst.result {
                        val_range[res.0 as usize] = Some(out);
                    }
                }
                Op::Guard(g) => match g {
                    crate::ir::types::GuardOp::RequireBool { val } => {
                        let r = val_range[val.0 as usize].as_ref()?;
                        if !is_bool(r) {
                            return None;
                        }
                    }
                    crate::ir::types::GuardOp::Value { val } => {
                        val_range[val.0 as usize].as_ref()?;
                    }
                    crate::ir::types::GuardOp::Orderable { left, right } => {
                        let lr = val_range[left.0 as usize].as_ref()?;
                        let rr = val_range[right.0 as usize].as_ref()?;
                        let nat = candidate_nature(lr)?;
                        if !crate::model::same_nature(&nat, &candidate_nature(rr)?)
                            || !sets::is_orderable_nature(eval, &nat)
                        {
                            return None;
                        }
                    }
                    crate::ir::types::GuardOp::ArithDomain { op, left, right } => {
                        let lr = val_range[left.0 as usize].as_ref()?;
                        let rr = val_range[right.0 as usize].as_ref()?;
                        if !is_int(lr) || !is_int(rr) {
                            return None;
                        }
                        if matches!(op, BinaryOp::Div | BinaryOp::Mod)
                            && !matches!(singleton_value(rr), Some(Value::Int(v)) if !v.is_zero())
                        {
                            return None;
                        }
                    }
                    crate::ir::types::GuardOp::RequireSet { val } => {
                        let r = val_range[val.0 as usize].as_ref()?;
                        let set = singleton_value(r)?;
                        if !sets::is_set(eval, set) {
                            return None;
                        }
                    }
                    crate::ir::types::GuardOp::Belongs { val, set, .. } => {
                        let vr = val_range[val.0 as usize].as_ref()?;
                        let sr = val_range[set.0 as usize].as_ref()?;
                        let s = singleton_value(sr)?;
                        if !range_satisfies_constraint(vr, s) {
                            return None;
                        }
                    }
                    _ => return None,
                },
                Op::StabilityPush
                | Op::StabilityMergeTop
                | Op::StabilityMergeShortCircuit { .. } => {}
                Op::TrapError { .. } | Op::NoValue => return None,
                _ => return None,
            }
        }

        let push_edge = |target: BlockId,
                         edge_args: &[ValId],
                         reachable: &mut [bool],
                         val_range: &mut [Option<Value>]|
         -> Option<()> {
            reachable[target.0 as usize] = true;
            let tbb = &template.blocks[target.0 as usize];
            for (bp, arg) in tbb.params.iter().zip(edge_args.iter()) {
                let ar = val_range[arg.0 as usize].clone()?;
                let merged = match &val_range[bp.val.0 as usize] {
                    None => ar,
                    Some(prev) => sets::union_ranges(prev.clone(), ar),
                };
                val_range[bp.val.0 as usize] = Some(merged);
            }
            Some(())
        };

        match &bb.term {
            Terminator::Jump { target, args } => {
                push_edge(*target, args, &mut reachable, &mut val_range)?;
            }
            Terminator::Branch {
                cond,
                then_bb,
                then_args,
                else_bb,
                else_args,
            } => {
                let cr = val_range[cond.0 as usize].as_ref()?;
                if !is_bool(cr) {
                    return None;
                }
                if let Some(Value::Bool(b)) = singleton_value(cr) {
                    if *b {
                        push_edge(*then_bb, then_args, &mut reachable, &mut val_range)?;
                    } else {
                        push_edge(*else_bb, else_args, &mut reachable, &mut val_range)?;
                    }
                } else {
                    push_edge(*then_bb, then_args, &mut reachable, &mut val_range)?;
                    push_edge(*else_bb, else_args, &mut reachable, &mut val_range)?;
                }
            }
            Terminator::Return(Some(v)) => {
                let r = val_range[v.0 as usize].clone()?;
                return_range = Some(match return_range {
                    None => r,
                    Some(prev) => sets::union_ranges(prev, r),
                });
            }
            Terminator::Return(None) | Terminator::Unreachable => return None,
        }
    }

    return_range
}

fn bind_normal_ir_call_args(
    unnamed: &[ValId],
    named: &[(String, ValId)],
    param_space: &Shape,
    param_order: &[String],
    param_defaults: &crate::model::Record,
    val_range: &[Option<Value>],
) -> Option<HashMap<String, Value>> {
    if param_space.predicate.is_some() {
        return None;
    }
    let mut bound: HashMap<String, Value> = HashMap::new();
    for (name, val) in named {
        if bound.contains_key(name) || !param_space.fields.contains_key(name) {
            return None;
        }
        let range = val_range[val.0 as usize].clone()?;
        bound.insert(name.clone(), range);
    }
    let remaining: Vec<&String> = param_order
        .iter()
        .filter(|name| !bound.contains_key(*name))
        .collect();
    if unnamed.len() > remaining.len() {
        return None;
    }
    for (val, name) in unnamed.iter().zip(remaining) {
        let range = val_range[val.0 as usize].clone()?;
        bound.insert(name.clone(), range);
    }
    for (param_name, constraint) in &param_space.fields {
        let arg_range = if let Some(range) = bound.get(param_name) {
            range.clone()
        } else {
            let default_val = param_defaults.0.get(param_name)?;
            let range = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![default_val.clone()])));
            bound.insert(param_name.clone(), range.clone());
            range
        };
        if !range_satisfies_constraint(&arg_range, constraint) {
            return None;
        }
    }
    Some(bound)
}

fn normally_yields_ir_call(
    eval: &Evaluator,
    comp: &Computation,
    unnamed: &[ValId],
    named: &[(String, ValId)],
    val_range: &[Option<Value>],
    budget: usize,
) -> Option<Value> {
    match comp {
        Computation::Native {
            id,
            param_space,
            param_order,
            param_defaults,
            ..
        } => {
            if !is_total_normal_native(*id) {
                return None;
            }
            let _bound = bind_normal_ir_call_args(
                unnamed,
                named,
                param_space,
                param_order,
                param_defaults,
                val_range,
            )?;
            Some(sets::native_result_space(eval, *id))
        }
        Computation::UserLambda {
            param_space,
            param_order,
            param_defaults,
            captures,
            result_constraint,
            ..
        } => {
            let bound = bind_normal_ir_call_args(
                unnamed,
                named,
                param_space,
                param_order,
                param_defaults,
                val_range,
            )?;
            let tid = ensure_computation_template(eval, comp)?;
            let template = eval.ir_store.borrow().template(tid).clone();
            let yielded = template_normally_yields(eval, &template, captures, &bound, budget)?;
            match result_constraint {
                None => Some(yielded),
                Some(ResultConstraint::Fixed(expected)) => {
                    range_satisfies_constraint(&yielded, expected).then_some(yielded)
                }
                Some(ResultConstraint::Dependent(_)) => None,
            }
        }
        _ => None,
    }
}

// ============================================================================
// Result-space inference (`lambda_result_space`, `callable_value_result_space`)
// ============================================================================

pub(crate) fn extract_field_constraint_from_set(params: &Value, field: &str) -> Option<Value> {
    match params {
        Value::Shape(sh) => sh.fields.get(field).cloned(),
        Value::EnumeratedSet(es) => {
            let mut vals = Vec::new();
            for item in &es.0 {
                match item {
                    Value::Record(r) => vals.push(r.0.get(field)?.clone()),
                    Value::StructValue(sv) => vals.push(sv.members.get(field)?.clone()),
                    _ => return None,
                }
            }
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                vals,
            ))))
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => match (
                extract_field_constraint_from_set(a, field),
                extract_field_constraint_from_set(b, field),
            ) {
                (Some(fa), Some(fb)) => Some(sets::intersect_constraints(fa, fb)),
                (Some(f), None) | (None, Some(f)) => Some(f),
                (None, None) => None,
            },
            ComposedSet::Union(a, b) => {
                let fa = extract_field_constraint_from_set(a, field)?;
                let fb = extract_field_constraint_from_set(b, field)?;
                Some(sets::union_ranges(fa, fb))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Conservative value-range analysis for a computation over argument set `params`,
/// powered by IR lowering and in-place refinement (`src/ir/refine.rs`).
pub fn lambda_result_space(
    eval: &mut Evaluator,
    comp: &Computation,
    params: &Value,
    span: Option<crate::diag::Span>,
) -> Result<Value, crate::eval::Signal> {
    thread_local! {
        static RS_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    let cur_depth = RS_DEPTH.with(|d| d.get());
    if cur_depth >= 16 {
        return Ok(match comp.result_constraint() {
            Some(ResultConstraint::Fixed(rc)) => rc,
            _ => Value::UniversalSet,
        });
    }
    RS_DEPTH.with(|d| d.set(cur_depth + 1));
    let res = lambda_result_space_inner(eval, comp, params, span);
    RS_DEPTH.with(|d| d.set(cur_depth));
    res
}

fn lambda_result_space_inner(
    eval: &mut Evaluator,
    comp: &Computation,
    params: &Value,
    span: Option<crate::diag::Span>,
) -> Result<Value, crate::eval::Signal> {
    if params.is_empty_enumerated_set() {
        return Ok(params.clone());
    }
    if let Some(ResultConstraint::Dependent(dependent)) = comp.result_constraint() {
        return Ok(
            crate::ir::signatures::dependent_result_bound(eval, &dependent, params)
                .unwrap_or(Value::UniversalSet),
        );
    }
    match comp {
        Computation::Native { id, .. } => match id {
            NativeId::MathIntAdd => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(sets::int_binary_arith_range(BinaryOp::Add, &self_c, &rhs_c))
            }
            NativeId::MathIntSub => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(sets::int_binary_arith_range(BinaryOp::Sub, &self_c, &rhs_c))
            }
            NativeId::MathIntMul => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(sets::int_binary_arith_range(BinaryOp::Mul, &self_c, &rhs_c))
            }
            NativeId::MathIntDiv => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(sets::int_binary_arith_range(BinaryOp::Div, &self_c, &rhs_c))
            }
            NativeId::MathIntRem => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(sets::int_binary_arith_range(BinaryOp::Mod, &self_c, &rhs_c))
            }
            NativeId::MathIntNeg => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(sets::int_neg_range(&self_c))
            }
            _ => Ok(sets::native_result_space(eval, *id)),
        },
        Computation::Ffi(ffi) => Ok(ffi
            .result_constraint
            .clone()
            .unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())))),
        Computation::PredicateLambda { .. } => {
            Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                Value::Bool(true),
                Value::Bool(false),
            ]))))
        }
        Computation::RecursiveKnot { key, .. } => {
            let resolved = comp.try_target().ok_or_else(|| {
                eval.trap_error(
                    "cannot query `result_space` of unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            if let Some((_, assumed)) = eval
                .active_recursive_ranges
                .iter()
                .rev()
                .find(|(k, _)| crate::model::same::same_recursive_key(k, key))
            {
                return Ok(assumed.clone());
            }
            if let Some(dc) = comp.declared_constraint() {
                if let Some(bound) = extract_constraint_result_bound(&dc) {
                    return Ok(bound);
                }
            }

            // Single-step nature widening for unannotated recursive computations.
            let empty = Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
            eval.active_recursive_ranges.push((key.clone(), empty));
            let base_range = lambda_result_space(eval, &resolved, params, span)?;
            eval.active_recursive_ranges.pop();

            if let Ok(Value::EnumeratedSet(nats)) =
                sets::natures_in_set(eval, &base_range, eval.config.proof_budget, span)
            {
                if !nats.0.is_empty() {
                    let mut iter = nats.0.iter().cloned();
                    let mut candidate = iter.next().unwrap();
                    for next_nat in iter {
                        candidate =
                            Value::ComposedSet(Rc::new(ComposedSet::Union(candidate, next_nat)));
                    }
                    eval.active_recursive_ranges
                        .push((key.clone(), candidate.clone()));
                    let inductive_range = lambda_result_space(eval, &resolved, params, span)?;
                    eval.active_recursive_ranges.pop();
                    if matches!(
                        sets::try_subset(
                            eval,
                            &inductive_range,
                            &candidate,
                            eval.config.proof_budget,
                            span
                        )?,
                        Some(true)
                    ) {
                        return Ok(candidate);
                    }
                }
            }
            Ok(Value::UniversalSet)
        }
        Computation::UserLambda {
            origin,
            param_space,
            param_names,
            captures,
            result_constraint,
            ..
        } => {
            let mut store = crate::ir::IrStore::new();
            let body_range = if let Ok(tid) =
                Lowerer::lower_user_lambda(&mut store, format!("rs@{origin}"), comp)
            {
                let cap_constraints: Vec<Value> = captures
                    .iter()
                    .map(|(_, v)| Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v.clone()]))))
                    .collect();
                let arg_constraints: Vec<Value> = param_names
                    .iter()
                    .map(|pname| {
                        extract_field_constraint_from_set(params, pname)
                            .or_else(|| param_space.fields.get(pname).cloned())
                            .unwrap_or(Value::UniversalSet)
                    })
                    .collect();
                let key = crate::ir::types::SpecializationKey {
                    template: tid,
                    capture_constraints: cap_constraints,
                    arg_constraints,
                    registry_mode: crate::ir::types::RegistryMode::Open {
                        revision: eval.registry.revision(),
                    },
                };
                let iid = store.materialize(key);
                crate::ir::refine::refine_instance(&mut store, eval, iid);
                store.instance(iid).summary.result_constraint.clone()
            } else {
                Value::UniversalSet
            };

            if let Some(ResultConstraint::Fixed(rc)) = result_constraint {
                if matches!(body_range, Value::UniversalSet) {
                    return Ok(rc.clone());
                }
                if matches!(
                    sets::try_subset(eval, &body_range, rc, eval.config.proof_budget, span),
                    Ok(Some(true))
                ) {
                    return Ok(body_range);
                }
                if matches!(
                    sets::try_subset(eval, rc, &body_range, eval.config.proof_budget, span),
                    Ok(Some(true))
                ) {
                    return Ok(rc.clone());
                }
                return Ok(Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                    body_range,
                    rc.clone(),
                ))));
            }
            Ok(body_range)
        }
    }
}

pub(crate) fn callable_value_result_space(
    eval: &mut Evaluator,
    callee: &Value,
    arg_shape: &Value,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    match callee {
        Value::Computation(c) => {
            lambda_result_space(eval, c, arg_shape, None).unwrap_or(Value::UniversalSet)
        }
        Value::Nature(n) => Value::Nature(n.clone()),
        other => {
            if let Some(callable_trait) = eval.registry.callable_trait.clone() {
                if let Some(impl_sv) = eval
                    .registry
                    .get_implementation(&callable_trait, &other.nature())
                {
                    if let Some(rs_fn) = impl_sv.members.get("result_space").cloned() {
                        let mut args = std::collections::BTreeMap::new();
                        args.insert("self".to_string(), other.clone());
                        args.insert("params".to_string(), arg_shape.clone());
                        if let Ok(crate::eval::Completion::Value(v)) =
                            crate::eval::call::invoke_value_direct(
                                eval,
                                &rs_fn,
                                Value::Record(Rc::new(crate::model::Record(args))),
                                None,
                            )
                        {
                            return v;
                        }
                    }
                }
            }
            Value::UniversalSet
        }
    }
}

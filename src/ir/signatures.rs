use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::{call, sets, Completion, Evaluator, Signal};
use crate::ir::lower::Lowerer;
use crate::ir::query::{
    callable_value_result_space, classify_value_producer, ensure_computation_template,
    extract_field_constraint_from_set, is_pure, lambda_result_space,
};
use crate::ir::refine::{compute_rpo, refine_instance};
use crate::ir::types::{
    BlockId, GuardOp, Instance, Op, RegistryMode, SpecializationKey, Terminator, ValId,
};
use crate::ir::IrStore;
use crate::model::{
    same, same_nature, ChirpInt, ComposedSet, Computation, DependentResult, EnumeratedSet,
    NativeId, Nature, Record, ResultConstraint, Shape, Signature, Trait, Value,
};
use crate::syntax::ast::BinaryOp;

fn singleton_set(value: Value) -> Value {
    Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![value])))
}

fn singleton_empty() -> Value {
    Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
}

fn sole_value(constraint: &Value) -> Option<&Value> {
    let Value::EnumeratedSet(values) = constraint else {
        return None;
    };
    let [value] = values.0.as_slice() else {
        return None;
    };
    Some(value)
}

/// Evaluates `candidate ∈ Signature` soundly (`02_exec_model.md#establishing-facts`).
pub fn check_signature_belongs(
    eval: &mut Evaluator,
    candidate: &Value,
    cs: &Signature,
    span: Option<Span>,
) -> Result<bool, Signal> {
    // 1. Candidate must implement `_Callable` (or be Computation/Nature pre-bootstrap).
    let is_callable = if let Some(callable_trait) = &eval.registry.callable_trait {
        eval.registry
            .implements(callable_trait, &candidate.nature())
    } else {
        matches!(candidate, Value::Computation(_) | Value::Nature(_))
    };
    if !is_callable {
        return Ok(false);
    }

    // 2. Check parameter space and defaults compatibility.
    if let Value::Nature(n) = candidate {
        if !n.is_struct() && !matches!(n, Nature::Nature) {
            return Ok(false);
        }
    }
    let (cand_ps, cand_pd) = call::resolve_callable_params(eval, candidate, span)?;

    // Every field in `cs.input` must exist in `cand_ps`.
    for k in cs.input.fields.keys() {
        if !cand_ps.fields.contains_key(k) {
            return Ok(false);
        }
    }

    // Every extra field in `cand_ps` must have a default in `cand_pd`.
    for k in cand_ps.fields.keys() {
        if !cs.input.fields.contains_key(k) && !cand_pd.0.contains_key(k) {
            return Ok(false);
        }
    }

    // Positional order compatibility: skip when the signature has an empty positional order.
    if !cs.param_order.is_empty() {
        let cand_order = call::resolve_callable_param_order(eval, candidate, &cand_ps, span)?;

        let filtered: Vec<&String> = cand_order
            .iter()
            .filter(|label| {
                !cs.input.fields.contains_key(*label) || cs.param_order.contains(*label)
            })
            .collect();
        if filtered.len() < cs.param_order.len()
            || !cs
                .param_order
                .iter()
                .zip(filtered.iter())
                .all(|(s, c)| s == *c)
        {
            return Ok(false);
        }
    }

    // Every completed record from `cs.input` + `cand_pd` must belong to `cand_ps`.
    for (k, cs_field_c) in &cs.input.fields {
        let cand_field_c = &cand_ps.fields[k];
        match sets::try_subset(
            eval,
            cs_field_c,
            cand_field_c,
            eval.config.proof_budget,
            span,
        )? {
            Some(true) => {}
            Some(false) => return Ok(false),
            None => {
                return Err(eval.trap_error(
                    format!("cannot establish parameter constraint inclusion for `{k}` in signature check"),
                    span,
                ));
            }
        }
    }

    // If `cand_ps` has a whole-record predicate, check implication from `cs.input.predicate`.
    if let Some(cand_pred) = &cand_ps.predicate {
        let implied = cs
            .input
            .predicate
            .as_ref()
            .is_some_and(|cs_pred| predicate_implies(eval, &cs.input, cs_pred, cand_pred))
            || prove_parameter_predicate(eval, &cs.input, &cand_pd, cand_pred);
        if !implied {
            return Err(eval.trap_error(
                "cannot establish candidate callable's whole-record parameter predicate over signature input",
                span,
            ));
        }
    }

    // 3. If no result constraint is present, we're done!
    let Some(res_constraint) = &cs.result else {
        return Ok(true);
    };

    if matches!(res_constraint, ResultConstraint::Dependent(_)) {
        if let Value::Computation(computation) = candidate {
            if known_no_normal_return(eval, computation, None) {
                return Ok(true);
            }
        }
    }

    // 4. Check value production and result range.
    match classify_value_producer(eval, candidate) {
        Some(false) => return Ok(false),
        Some(true) => {}
        None => {
            return Err(eval.trap_error(
                "cannot establish whether candidate callable is a value producer",
                span,
            ));
        }
    }

    let declared = match candidate {
        Value::Computation(comp) => comp.result_constraint(),
        _ => None,
    };
    if matches!(res_constraint, ResultConstraint::Dependent(_))
        || matches!(declared, Some(ResultConstraint::Dependent(_)))
    {
        return check_dependent_signature(
            eval,
            candidate,
            cs,
            &cand_pd,
            res_constraint,
            declared.as_ref(),
            span,
        );
    }
    let ResultConstraint::Fixed(res_constraint) = res_constraint else {
        unreachable!();
    };

    // An enforced annotation bounds every normally returned value.
    if let Value::Computation(comp) = candidate {
        if let Some(ResultConstraint::Fixed(declared)) = comp.result_constraint() {
            let invariant = |v: &Value| match v {
                Value::Nature(_) | Value::EnumeratedSet(_) => true,
                Value::RangeSet(range) => {
                    matches!(range.bound_nature(), Nature::Int | Nature::Char)
                }
                _ => false,
            };
            if same(&declared, res_constraint)
                || ((is_pure(eval, candidate)
                    || (invariant(&declared) && invariant(res_constraint)))
                    && matches!(
                        sets::try_subset(
                            eval,
                            &declared,
                            res_constraint,
                            eval.config.proof_budget,
                            span
                        ),
                        Ok(Some(true))
                    ))
            {
                return Ok(true);
            }
        }
    }

    // Build completed input shape for `result_space`
    let mut completed_fields = cs.input.fields.clone();
    for (k, dv) in &cand_pd.0 {
        if !completed_fields.contains_key(k) {
            completed_fields.insert(k.clone(), singleton_set(dv.clone()));
        }
    }
    let completed_shape = Value::Shape(Rc::new(Shape {
        fields: completed_fields,
        predicate: cs.input.predicate.clone(),
    }));

    let reported = match candidate {
        Value::Computation(c) => lambda_result_space(eval, c, &completed_shape, span)?,
        Value::Nature(n) => Value::Nature(n.clone()),
        other => {
            let callable_trait = eval.registry.callable_trait.clone().unwrap();
            let impl_sv = eval
                .registry
                .get_implementation(&callable_trait, &other.nature())
                .unwrap();
            let rs_fn = impl_sv.members.get("result_space").unwrap();
            let mut args = BTreeMap::new();
            args.insert("self".to_string(), other.clone());
            args.insert("params".to_string(), completed_shape);
            match call::invoke_value_direct(
                eval,
                rs_fn,
                Value::Record(Rc::new(Record(args))),
                span,
            )? {
                Completion::Value(v) => v,
                Completion::NoValue => {
                    return Err(eval.trap_error(
                        "`_Callable.result_space` completed without yielding a set",
                        span,
                    ));
                }
            }
        }
    };

    // For effectful callables, first check guaranteed post-registration return states.
    if !is_pure(eval, candidate) {
        if let Value::Computation(comp) = candidate {
            let extra = collect_guaranteed_registrations(eval, comp);
            if !extra.is_empty()
                && check_subset_with_registrations(eval, &reported, res_constraint, &extra)
            {
                return Ok(true);
            }
        }
    }

    // Check `reported ⊆ res_constraint` in entry state.
    match sets::try_subset(
        eval,
        &reported,
        res_constraint,
        eval.config.proof_budget,
        span,
    )? {
        Some(true) => {
            if is_pure(eval, candidate)
                || matches!(candidate, Value::Nature(_))
                || !sets::constraint_depends_on_open_trait(eval, res_constraint)
            {
                return Ok(true);
            }
            Err(eval.trap_error(
                "cannot establish result constraint in all reachable return registry states for effectful callable",
                span,
            ))
        }

        Some(false) => {
            if !is_pure(eval, candidate)
                && sets::constraint_depends_on_open_trait(eval, res_constraint)
            {
                return Err(eval.trap_error(
                    "cannot establish whether effectful callable registers open trait before returning",
                    span,
                ));
            }
            Ok(false)
        }

        None => {
            if let Ok(sets::BelongsRange::AlwaysFalse) = sets::belongs_range(
                eval,
                res_constraint,
                &reported,
                eval.config.proof_budget,
                span,
            ) {
                if !reported.is_empty_enumerated_set() {
                    return Ok(false);
                }
            }
            Err(eval.trap_error(
                format!("cannot establish whether callable result range `{reported}` is a subset of `{res_constraint}`"),
                span,
            ))
        }
    }
}

// ============================================================================
// IR-based predicate & registration helpers for signature belonging
// ============================================================================

/// Matches a `PredicateLambda` whose IR body is `param_a ∈ param_b`.
fn parameter_belonging(eval: &Evaluator, predicate: &Computation) -> Option<(String, String)> {
    let Computation::PredicateLambda { .. } = predicate else {
        return None;
    };
    let tid = ensure_computation_template(eval, predicate)?;
    let store = eval.ir_store.borrow();
    let tmpl = store.template(tid);
    if tmpl.blocks.len() != 1 {
        return None;
    }
    let bb = &tmpl.blocks[0];
    let Terminator::Return(Some(ret_v)) = &bb.term else {
        return None;
    };
    let n_caps = tmpl.capture_names.len();
    let param_name_of = |v: ValId| -> Option<String> {
        let mut cur = v;
        for inst in bb.insts.iter().rev() {
            if inst.result == Some(cur) {
                if let Op::Copy(src) = inst.op {
                    cur = src;
                }
            }
        }
        bb.params
            .iter()
            .skip(n_caps)
            .position(|bp| bp.val == cur)
            .and_then(|idx| tmpl.param_names.get(idx).cloned())
    };
    for inst in &bb.insts {
        if inst.result == Some(*ret_v) {
            if let Op::Binary {
                op: BinaryOp::In,
                left,
                right,
            } = &inst.op
            {
                let lp = param_name_of(*left)?;
                let rp = param_name_of(*right)?;
                return Some((lp, rp));
            }
        }
    }
    None
}

/// Matches a `PredicateLambda` whose IR body is `param_p ∈ fn_val(param_arg)`.
fn match_param_in_unary_call(
    eval: &Evaluator,
    predicate: &Computation,
) -> Option<(String, Value, String)> {
    let Computation::PredicateLambda { captures, .. } = predicate else {
        return None;
    };
    let tid = ensure_computation_template(eval, predicate)?;
    let store = eval.ir_store.borrow();
    let tmpl = store.template(tid);
    if tmpl.blocks.len() != 1 {
        return None;
    }
    let bb = &tmpl.blocks[0];
    let Terminator::Return(Some(ret_v)) = &bb.term else {
        return None;
    };

    let n_caps = tmpl.capture_names.len();
    let mut known_val: Vec<Option<Value>> = vec![None; tmpl.next_val as usize];
    let mut param_of: Vec<Option<String>> = vec![None; tmpl.next_val as usize];
    for (i, cap_name) in tmpl.capture_names.iter().enumerate() {
        if let Some(bp) = bb.params.get(i) {
            if let Some((_, v)) = captures.iter().find(|(k, _)| k == cap_name) {
                known_val[bp.val.0 as usize] = Some(v.clone());
            } else if let Some(b) = eval.env.globals.get(cap_name) {
                known_val[bp.val.0 as usize] = Some(b.value.clone());
            }
        }
    }
    for (j, p_name) in tmpl.param_names.iter().enumerate() {
        if let Some(bp) = bb.params.get(n_caps + j) {
            param_of[bp.val.0 as usize] = Some(p_name.clone());
        }
    }

    let mut defs: HashMap<ValId, &Op> = HashMap::new();
    for inst in &bb.insts {
        if let Some(res) = inst.result {
            defs.insert(res, &inst.op);
            match &inst.op {
                Op::Const(v) => known_val[res.0 as usize] = Some(v.clone()),
                Op::Copy(src) => {
                    known_val[res.0 as usize] = known_val[src.0 as usize].clone();
                    param_of[res.0 as usize] = param_of[src.0 as usize].clone();
                }
                Op::LoadGlobal(name) => {
                    if let Some(b) = eval.env.globals.get(name) {
                        known_val[res.0 as usize] = Some(b.value.clone());
                    }
                }
                _ => {}
            }
        }
    }

    let Op::Binary {
        op: BinaryOp::In,
        left,
        right,
    } = defs.get(ret_v)?
    else {
        return None;
    };
    let lp = param_of[left.0 as usize].clone()?;
    let Op::DynamicCall {
        callee,
        unnamed,
        named,
        ..
    } = defs.get(right)?
    else {
        return None;
    };
    if unnamed.len() != 1 || !named.is_empty() {
        return None;
    }
    let fn_val = known_val[callee.0 as usize].clone()?;
    let arg_p = param_of[unnamed[0].0 as usize].clone()?;
    Some((lp, fn_val, arg_p))
}

fn predicate_implies(
    eval: &Evaluator,
    input: &Shape,
    cs_pred: &Computation,
    cand_pred: &Computation,
) -> bool {
    if crate::model::same::same_computation(cs_pred, cand_pred) {
        return true;
    }
    if let Some(relation) = parameter_belonging(eval, cs_pred) {
        if parameter_belonging(eval, cand_pred) == Some(relation) {
            return true;
        }
    }
    if let (Some((p1, v1, arg1)), Some((p2, v2, arg2))) = (
        match_param_in_unary_call(eval, cs_pred),
        match_param_in_unary_call(eval, cand_pred),
    ) {
        if p1 == p2 && arg1 == arg2 {
            if let (Value::Computation(n1), Value::Computation(n2)) = (v1, v2) {
                if let (
                    Computation::Native {
                        id: NativeId::ComputeParamSpace,
                        ..
                    },
                    Computation::Native { id: id2, .. },
                ) = (n1.as_ref(), n2.as_ref())
                {
                    let self_c = input.fields.get(&arg1);
                    if *id2 == NativeId::ComputeLambdaParamSpace
                        && matches!(self_c, Some(Value::Nature(Nature::Computation)))
                    {
                        return true;
                    }
                    if *id2 == NativeId::NaturesConstructionArgs
                        && matches!(self_c, Some(Value::Nature(Nature::Nature)))
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Collects `(Trait, Nature)` registrations that execute unconditionally on the entry path
/// of a `UserLambda` (via `_implement(trait=..., on=..., ...)` or `impl Trait for Nature`).
fn collect_guaranteed_registrations(
    eval: &Evaluator,
    comp: &Computation,
) -> Vec<(Rc<Trait>, Nature)> {
    let Computation::UserLambda { captures, .. } = comp else {
        return Vec::new();
    };
    let Some(tid) = ensure_computation_template(eval, comp) else {
        return Vec::new();
    };
    let store = eval.ir_store.borrow();
    let tmpl = store.template(tid);

    let mut known: Vec<Option<Value>> = vec![None; tmpl.next_val as usize];
    for (i, cap_name) in tmpl.capture_names.iter().enumerate() {
        if let Some(bp) = tmpl.blocks[0].params.get(i) {
            if let Some((_, v)) = captures.iter().find(|(k, _)| k == cap_name) {
                known[bp.val.0 as usize] = Some(v.clone());
            } else if let Some(b) = eval.env.globals.get(cap_name) {
                known[bp.val.0 as usize] = Some(b.value.clone());
            }
        }
    }

    let mut out = Vec::new();
    let mut cur_bb = BlockId(0);
    let mut visited = vec![false; tmpl.blocks.len()];
    while !visited[cur_bb.0 as usize] {
        visited[cur_bb.0 as usize] = true;
        let bb = &tmpl.blocks[cur_bb.0 as usize];
        for inst in &bb.insts {
            match &inst.op {
                Op::Const(v) => {
                    if let Some(res) = inst.result {
                        known[res.0 as usize] = Some(v.clone());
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
                            known[res.0 as usize] = Some(b.value.clone());
                        }
                    }
                }
                Op::ImplTrait {
                    trait_val,
                    target_val,
                    ..
                } => {
                    if let (Some(Value::Trait(t)), Some(Value::Nature(n))) = (
                        known[trait_val.0 as usize].as_ref(),
                        known[target_val.0 as usize].as_ref(),
                    ) {
                        out.push((t.clone(), n.clone()));
                    }
                }
                Op::DynamicCall { callee, named, .. } => {
                    let is_impl = matches!(
                        known[callee.0 as usize].as_ref(),
                        Some(Value::Computation(c))
                            if matches!(c.as_ref(), Computation::Native { id: NativeId::TraitsImplement, .. })
                    );
                    if is_impl {
                        let mut tr = None;
                        let mut nat = None;
                        for (k, v) in named {
                            if k == "trait" {
                                if let Some(Value::Trait(t)) = known[v.0 as usize].as_ref() {
                                    tr = Some(t.clone());
                                }
                            } else if k == "on" {
                                if let Some(Value::Nature(n)) = known[v.0 as usize].as_ref() {
                                    nat = Some(n.clone());
                                }
                            }
                        }
                        if let (Some(t), Some(n)) = (tr, nat) {
                            out.push((t, n));
                        }
                    }
                }
                _ => {}
            }
        }
        match &bb.term {
            Terminator::Jump { target, args } => {
                let tbb = &tmpl.blocks[target.0 as usize];
                for (bp, arg) in tbb.params.iter().zip(args.iter()) {
                    known[bp.val.0 as usize] = known[arg.0 as usize].clone();
                }
                cur_bb = *target;
            }
            _ => break,
        }
    }
    out
}

fn check_subset_with_registrations(
    eval: &Evaluator,
    reported: &Value,
    target: &Value,
    extra: &[(Rc<Trait>, Nature)],
) -> bool {
    let Value::Trait(tr) = target else {
        return false;
    };
    let check_nat = |nat: &Nature| {
        eval.registry.implements(tr, nat)
            || extra.iter().any(|(et, en)| {
                same_nature(en, nat)
                    && crate::model::same::same_computation(&et.factory, &tr.factory)
            })
    };
    match reported {
        Value::Nature(n) => check_nat(n),
        Value::EnumeratedSet(es) => es.0.iter().all(|v| check_nat(&v.nature())),
        _ => false,
    }
}

// ============================================================================
// Dependent result constraints & recursive validation (IR-backed)
// ============================================================================

pub(crate) fn dependent_result_bound(
    eval: &mut Evaluator,
    result: &DependentResult,
    params: &Value,
) -> Option<Value> {
    if let Some(param) = result.direct_parameter() {
        let possible = extract_field_constraint_from_set(params, param)?;
        let Value::EnumeratedSet(values) = possible else {
            return None;
        };
        let mut bound = singleton_empty();
        for value in &values.0 {
            let Value::Nature(_) = value else {
                return None;
            };
            bound = sets::union_ranges(bound, value.clone());
        }
        return Some(bound);
    }
    let Value::EnumeratedSet(records) = params else {
        return None;
    };
    let [Value::Record(record)] = records.0.as_slice() else {
        return None;
    };
    let set = result_constant(eval, result, record)?;
    (sets::is_set(eval, &set) && !sets::constraint_depends_on_open_trait(eval, &set)).then_some(set)
}

fn result_constant(
    eval: &mut Evaluator,
    result: &DependentResult,
    record: &Record,
) -> Option<Value> {
    let value = computation_constant(eval, &result.computation, record)?;
    match result.computation.result_constraint() {
        None => Some(value),
        Some(ResultConstraint::Fixed(set)) => {
            (known_belonging(eval, &value, &set) == Some(true)).then_some(value)
        }
        Some(ResultConstraint::Dependent(_)) => None,
    }
}

/// Refines a `UserLambda` in a scratch `IrStore` with exact captures and argument constraints.
fn refine_lambda_in_scratch(
    eval: &mut Evaluator,
    comp: &Computation,
    arg_constraints: Vec<Value>,
) -> Option<Instance> {
    let Computation::UserLambda {
        origin, captures, ..
    } = comp
    else {
        return None;
    };
    let mut store = IrStore::new();
    let tid = Lowerer::lower_user_lambda(&mut store, format!("dep@{origin}"), comp).ok()?;
    let cap_constraints: Vec<Value> = captures
        .iter()
        .map(|(_, v)| singleton_set(v.clone()))
        .collect();
    let key = SpecializationKey {
        template: tid,
        capture_constraints: cap_constraints,
        arg_constraints,
        registry_mode: RegistryMode::Open {
            revision: eval.registry.revision(),
        },
    };
    let iid = store.materialize(key);
    refine_instance(&mut store, eval, iid);
    Some(store.instance(iid).clone())
}

/// Recognizes structurally known normal results without running a computation.
fn computation_constant(
    eval: &mut Evaluator,
    comp: &Computation,
    record: &Record,
) -> Option<Value> {
    let Computation::UserLambda { param_names, .. } = comp else {
        return None;
    };
    let arg_constraints: Vec<Value> = param_names
        .iter()
        .map(|name| {
            record
                .0
                .get(name)
                .cloned()
                .map(singleton_set)
                .unwrap_or(Value::UniversalSet)
        })
        .collect();
    let inst = refine_lambda_in_scratch(eval, comp, arg_constraints)?;
    if !inst.summary.produces_value {
        return None;
    }
    sole_value(&inst.summary.result_constraint).cloned()
}

fn known_no_normal_return(
    eval: &mut Evaluator,
    computation: &Computation,
    args: Option<&Record>,
) -> bool {
    let Computation::UserLambda { param_names, .. } = computation else {
        return matches!(
            computation,
            Computation::Native {
                id: NativeId::ComputePanic | NativeId::SysExit,
                ..
            }
        );
    };
    let arg_constraints: Vec<Value> = param_names
        .iter()
        .map(|name| {
            args.and_then(|a| a.0.get(name))
                .cloned()
                .map(singleton_set)
                .unwrap_or(Value::UniversalSet)
        })
        .collect();
    let Some(inst) = refine_lambda_in_scratch(eval, computation, arg_constraints) else {
        return false;
    };
    let rpo = compute_rpo(&inst.blocks);
    !rpo.iter()
        .any(|bb_id| matches!(inst.blocks[bb_id.0 as usize].term, Terminator::Return(_)))
}

fn same_projected_result(
    expected: &DependentResult,
    actual: &DependentResult,
    input: &Shape,
) -> bool {
    if let (Some(a), Some(b)) = (expected.direct_parameter(), actual.direct_parameter()) {
        if a == b && input.fields.contains_key(a) {
            return true;
        }
    }
    crate::model::same::same_computation(&expected.computation, &actual.computation)
}

#[allow(clippy::too_many_arguments)]
fn check_dependent_signature(
    eval: &mut Evaluator,
    candidate: &Value,
    signature: &Signature,
    defaults: &Record,
    expected: &ResultConstraint,
    actual: Option<&ResultConstraint>,
    span: Option<Span>,
) -> Result<bool, Signal> {
    if let (ResultConstraint::Dependent(expected), Some(ResultConstraint::Dependent(actual))) =
        (expected, actual)
    {
        if same_projected_result(expected, actual, &signature.input) {
            return Ok(true);
        }
    }
    if let (Value::Computation(computation), ResultConstraint::Dependent(result)) =
        (candidate, expected)
    {
        if prove_dependent_body(eval, computation, result, &signature.input, defaults) {
            return Ok(true);
        }
    }

    let complete_shape = |mut fields: BTreeMap<String, Value>| {
        for (name, value) in &defaults.0 {
            fields
                .entry(name.clone())
                .or_insert_with(|| singleton_set(value.clone()));
        }
        Value::Shape(Rc::new(Shape {
            fields,
            predicate: signature.input.predicate.clone(),
        }))
    };
    let pure = is_pure(eval, candidate);

    let mut partitions = vec![(signature.input.fields.clone(), BTreeMap::new())];
    for (name, constraint) in &signature.input.fields {
        let Value::EnumeratedSet(values) = constraint else {
            continue;
        };
        if values.0.is_empty() {
            return Ok(true);
        }
        if partitions.len().saturating_mul(values.0.len()) > eval.config.proof_budget {
            continue;
        }
        partitions = partitions
            .into_iter()
            .flat_map(|(fields, exact)| {
                values.0.iter().map(move |value| {
                    let mut fields = fields.clone();
                    fields.insert(name.clone(), singleton_set(value.clone()));
                    let mut exact = exact.clone();
                    exact.insert(name.clone(), value.clone());
                    (fields, exact)
                })
            })
            .collect();
    }

    let mut inconclusive = false;
    for (fields, exact) in partitions {
        let record = Record(exact);
        let target = match expected {
            ResultConstraint::Fixed(set) => Some(set.clone()),
            ResultConstraint::Dependent(result) => result_constant(eval, result, &record),
        };
        let target_is_set = target.as_ref().is_some_and(|set| sets::is_set(eval, set));
        let bound = match candidate {
            Value::Computation(comp) => {
                lambda_result_space(eval, comp, &complete_shape(fields.clone()), span)?
            }
            Value::Nature(nature) => Value::Nature(nature.clone()),
            _ => callable_value_result_space(eval, candidate, &complete_shape(fields.clone()), 8),
        };
        if bound.is_empty_enumerated_set() {
            continue;
        }
        if let Some(target) = &target {
            if target_is_set
                && (pure
                    || (!sets::constraint_depends_on_open_trait(eval, target)
                        && !sets::constraint_depends_on_open_trait(eval, &bound)))
                && matches!(
                    sets::try_subset(eval, &bound, target, eval.config.proof_budget, span),
                    Ok(Some(true))
                )
            {
                continue;
            }
        }

        if let Value::Computation(comp) = candidate {
            let example = fields
                .iter()
                .map(|(name, constraint)| {
                    sample_argument(constraint).map(|value| (name.clone(), value))
                })
                .collect::<Option<BTreeMap<_, _>>>();
            if let Some(example) = example {
                let args = Record(example);
                let admitted = signature.input.predicate.is_none()
                    || simple_predicate_holds(eval, &signature.input, &args);
                let mut completed = defaults.0.clone();
                completed.extend(args.0.clone());
                let completed = Record(completed);
                if admitted {
                    if let Some(value) = computation_constant(eval, comp, &completed) {
                        let satisfied = match actual {
                            None => true,
                            Some(ResultConstraint::Fixed(set)) => {
                                known_belonging(eval, &value, set) == Some(true)
                            }
                            Some(ResultConstraint::Dependent(result)) => {
                                result_constant(eval, result, &completed).is_some_and(|set| {
                                    known_belonging(eval, &value, &set) == Some(true)
                                })
                            }
                        };
                        if satisfied {
                            let required = match expected {
                                ResultConstraint::Fixed(set) => Some(set.clone()),
                                ResultConstraint::Dependent(result) => {
                                    result_constant(eval, result, &args)
                                }
                            };
                            if let Some(set) = required {
                                if known_belonging(eval, &value, &set) == Some(false) {
                                    return Ok(false);
                                }
                                if let Some(set_trait) = eval.registry.set_trait.clone() {
                                    if !sets::check_trait_belongs(eval, &set_trait, &set.nature()) {
                                        return Ok(false);
                                    }
                                }
                            } else if let ResultConstraint::Dependent(result) = expected {
                                if result_cannot_yield_set(eval, result, &args) {
                                    return Ok(false);
                                }
                            }
                        }
                    }
                }
            }
        }
        inconclusive = true;
    }
    if inconclusive {
        Err(eval.trap_error(
            "cannot establish pointwise callable result constraint",
            span,
        ))
    } else {
        Ok(true)
    }
}

fn result_cannot_yield_set(eval: &mut Evaluator, result: &DependentResult, args: &Record) -> bool {
    if classify_value_producer(eval, &Value::Computation(result.computation.clone())) == Some(false)
    {
        return true;
    }
    if let Some(ResultConstraint::Fixed(set)) = result.computation.result_constraint() {
        if computation_constant(eval, &result.computation, args)
            .is_some_and(|value| known_belonging(eval, &value, &set) == Some(false))
        {
            return true;
        }
    }
    known_no_normal_return(eval, &result.computation, Some(args))
}

fn sample_argument(constraint: &Value) -> Option<Value> {
    match constraint {
        Value::EnumeratedSet(values) => values.0.first().cloned(),
        Value::Nature(Nature::Int) | Value::UniversalSet => Some(Value::Int(ChirpInt::from_i64(0))),
        Value::Nature(Nature::Bool) => Some(Value::Bool(false)),
        Value::Nature(Nature::String) => {
            Some(Value::String(crate::model::ChirpString::from_str("")))
        }
        _ => None,
    }
}

fn known_belonging(eval: &Evaluator, value: &Value, set: &Value) -> Option<bool> {
    match set {
        Value::Nature(nature) => Some(same_nature(&value.nature(), nature)),
        Value::EnumeratedSet(values) => Some(values.0.iter().any(|entry| same(value, entry))),
        Value::UniversalSet => Some(true),
        Value::Trait(trait_) => {
            let nature = value.nature();
            if eval.registry.implements(trait_, &nature) {
                Some(true)
            } else if eval.registry.is_trait_sealed(trait_)
                || eval.registry.is_excluded(trait_, &nature)
            {
                Some(false)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn simple_predicate_holds(eval: &Evaluator, shape: &Shape, args: &Record) -> bool {
    let Some(predicate) = &shape.predicate else {
        return true;
    };
    let Some((value, set)) = parameter_belonging(eval, predicate) else {
        return false;
    };
    match (args.0.get(&value), args.0.get(&set)) {
        (Some(value), Some(set)) => known_belonging(eval, value, set) == Some(true),
        _ => false,
    }
}

fn prove_parameter_predicate(
    eval: &mut Evaluator,
    input: &Shape,
    defaults: &Record,
    predicate: &Computation,
) -> bool {
    let Some((value, set)) = parameter_belonging(eval, predicate) else {
        return false;
    };
    let constraint = |name: &str| {
        input
            .fields
            .get(name)
            .cloned()
            .or_else(|| defaults.0.get(name).cloned().map(singleton_set))
    };
    let (Some(value_range), Some(Value::EnumeratedSet(sets))) =
        (constraint(&value), constraint(&set))
    else {
        return false;
    };
    sets.0
        .iter()
        .all(|set| prove_subset(eval, &value_range, set))
}

fn prove_subset(eval: &mut Evaluator, from: &Value, to: &Value) -> bool {
    sets::is_set(eval, to)
        && !sets::constraint_depends_on_open_trait(eval, to)
        && matches!(
            sets::try_subset(eval, from, to, eval.config.proof_budget, None),
            Ok(Some(true))
        )
}

/// Checks if a dependent result lambda returns `{param}` for some parameter `param`.
fn singleton_result_parameter(eval: &Evaluator, result: &DependentResult) -> Option<String> {
    let Computation::UserLambda {
        result_constraint: None,
        ..
    } = result.computation.as_ref()
    else {
        return None;
    };
    let tid = ensure_computation_template(eval, &result.computation)?;
    let store = eval.ir_store.borrow();
    let tmpl = store.template(tid);
    if tmpl.blocks.len() != 1 {
        return None;
    }
    let bb = &tmpl.blocks[0];
    let Terminator::Return(Some(ret_v)) = &bb.term else {
        return None;
    };
    let n_caps = tmpl.capture_names.len();
    let mut param_of: Vec<Option<String>> = vec![None; tmpl.next_val as usize];
    for (j, p_name) in tmpl.param_names.iter().enumerate() {
        if let Some(bp) = bb.params.get(n_caps + j) {
            param_of[bp.val.0 as usize] = Some(p_name.clone());
        }
    }
    let mut enum_single: HashMap<ValId, ValId> = HashMap::new();
    for inst in &bb.insts {
        if let Some(res) = inst.result {
            match &inst.op {
                Op::Copy(src) => {
                    param_of[res.0 as usize] = param_of[src.0 as usize].clone();
                    if let Some(&inner) = enum_single.get(src) {
                        enum_single.insert(res, inner);
                    }
                }
                Op::MakeEnumeratedSet(items) if items.len() == 1 => {
                    enum_single.insert(res, items[0]);
                }
                _ => {}
            }
        }
    }
    let item = enum_single.get(ret_v)?;
    param_of[item.0 as usize].clone()
}

/// Check normal returns against a dependent declaration before assuming it for
/// recursive calls.
pub(crate) fn validate_recursive_dependent_result(
    eval: &mut Evaluator,
    computation: &Computation,
    result: &DependentResult,
    span: Option<Span>,
) -> Result<(), Signal> {
    let input = computation
        .try_param_space()
        .ok_or_else(|| eval.trap_error("cannot establish recursive dependent result", span))?;
    if prove_dependent_body(eval, computation, result, &input, &Record::empty()) {
        Ok(())
    } else {
        Err(eval.trap_error(
            "cannot establish recursive dependent result or recursive argument admission",
            span,
        ))
    }
}

enum ResultTarget {
    Parameter(String),
    Singleton(String),
    Fixed(Value),
}

#[derive(Clone)]
struct IrResultFacts {
    aliases: Vec<Option<String>>,
    /// Known `(value_param, set_param)` belonging relations.
    belonging: Vec<(String, String)>,
    /// Exact original parameter values when narrowed to a singleton on this path.
    exact_params: HashMap<String, Value>,
    /// Per-ValId constraint overrides on this path (e.g. from `x == v` or `x ∈ S`).
    val_constraints: Vec<Value>,
    /// Verified calls whose result is held by a `ValId` (propagated through copies and phis).
    proven_calls: HashMap<ValId, (Rc<Computation>, IrProofFields)>,
}

impl IrResultFacts {
    fn establish_relation(&mut self, eval: &Evaluator, val_id: ValId, set_id: ValId) {
        let (Some(v_alias), Some(s_alias)) = (
            self.aliases[val_id.0 as usize].clone(),
            self.aliases[set_id.0 as usize].clone(),
        ) else {
            return;
        };
        let stable = match &self.val_constraints[set_id.0 as usize] {
            Value::Nature(Nature::Nature) => true,
            Value::EnumeratedSet(values) => values.0.iter().all(|set| {
                sets::is_set(eval, set) && !sets::constraint_depends_on_open_trait(eval, set)
            }),
            _ => false,
        };
        if stable
            && !self
                .belonging
                .iter()
                .any(|(v, s)| v == &v_alias && s == &s_alias)
        {
            self.belonging.push((v_alias, s_alias));
        }
    }

    fn original_set(&self, name: &str) -> Option<Value> {
        self.exact_params.get(name).cloned()
    }
}

type IrProofFields = BTreeMap<String, (Value, Option<ValId>)>;

fn prove_dependent_body(
    eval: &mut Evaluator,
    computation: &Computation,
    result: &DependentResult,
    input: &Shape,
    defaults: &Record,
) -> bool {
    let Computation::UserLambda {
        param_space,
        param_names,
        ..
    } = computation
    else {
        return false;
    };

    let arg_constraints: Vec<Value> = param_names
        .iter()
        .map(|name| {
            input
                .fields
                .get(name)
                .cloned()
                .or_else(|| defaults.0.get(name).cloned().map(singleton_set))
                .unwrap_or(Value::UniversalSet)
        })
        .collect();

    let Some(inst) = refine_lambda_in_scratch(eval, computation, arg_constraints) else {
        return false;
    };

    let rpo = compute_rpo(&inst.blocks);
    // If no reachable normal return exists (e.g. `while (true) {}` or `_panic`), vacuously valid.
    if !rpo
        .iter()
        .any(|bb_id| matches!(inst.blocks[bb_id.0 as usize].term, Terminator::Return(_)))
    {
        return true;
    }

    // Disallow loops in dependent body proof (matching original AST proof floor).
    for &bb_id in &rpo {
        if inst.blocks[bb_id.0 as usize].is_loop_header {
            return false;
        }
    }

    let mut aliases: Vec<Option<String>> = vec![None; inst.next_val as usize];
    let mut exact_params: HashMap<String, Value> = HashMap::new();
    let n_caps = inst.capture_names.len();
    for (j, pname) in inst.param_names.iter().enumerate() {
        if let Some(bp) = inst.blocks[0].params.get(n_caps + j) {
            aliases[bp.val.0 as usize] = Some(pname.clone());
            if let Some(v) = sole_value(&inst.val_constraints[bp.val.0 as usize]) {
                exact_params.insert(pname.clone(), v.clone());
            }
        }
    }

    let mut entry_facts = IrResultFacts {
        aliases,
        belonging: Vec::new(),
        exact_params,
        val_constraints: inst.val_constraints.clone(),
        proven_calls: HashMap::new(),
    };
    for predicate in [param_space.predicate.as_ref(), input.predicate.as_ref()]
        .into_iter()
        .flatten()
    {
        if let Some((v_name, s_name)) = parameter_belonging(eval, predicate) {
            if let (Some(vi), Some(si)) = (
                inst.param_names.iter().position(|p| p == &v_name),
                inst.param_names.iter().position(|p| p == &s_name),
            ) {
                if let (Some(vbp), Some(sbp)) = (
                    inst.blocks[0].params.get(n_caps + vi),
                    inst.blocks[0].params.get(n_caps + si),
                ) {
                    entry_facts.establish_relation(eval, vbp.val, sbp.val);
                }
            }
        }
    }

    let target = if let Some(name) = result.direct_parameter() {
        ResultTarget::Parameter(name.to_string())
    } else if let Some(name) = singleton_result_parameter(eval, result) {
        ResultTarget::Singleton(name)
    } else {
        let record = Record(
            input
                .fields
                .keys()
                .filter_map(|name| {
                    entry_facts
                        .original_set(name)
                        .map(|value| (name.clone(), value))
                })
                .collect(),
        );
        let Some(set) = result_constant(eval, result, &record).filter(|set| {
            sets::is_set(eval, set) && !sets::constraint_depends_on_open_trait(eval, set)
        }) else {
            return false;
        };
        ResultTarget::Fixed(set)
    };

    // Index instruction definitions across the CFG.
    let mut def_ops: HashMap<ValId, &Op> = HashMap::new();
    for &bb_id in &rpo {
        for i in &inst.blocks[bb_id.0 as usize].insts {
            if let Some(res) = i.result {
                def_ops.insert(res, &i.op);
            }
        }
    }

    let mut block_facts: HashMap<BlockId, Vec<IrResultFacts>> = HashMap::new();
    block_facts.insert(BlockId(0), vec![entry_facts]);

    // Walk blocks in RPO, verifying every reachable instruction and every reachable Return.
    for &bb_id in &rpo {
        let Some(incoming) = block_facts.get(&bb_id).cloned() else {
            continue;
        };
        if incoming.is_empty() {
            continue;
        }
        // Verify each incoming path (bounded by 8 paths to avoid exponential blowup).
        let paths: Vec<IrResultFacts> = if incoming.len() <= 8 {
            incoming
        } else {
            vec![merge_ir_result_facts(&incoming)]
        };

        for mut facts in paths {
            let bb = &inst.blocks[bb_id.0 as usize];
            let mut path_terminated = false;

            for i in &bb.insts {
                match &i.op {
                    Op::Copy(src) => {
                        if let Some(res) = i.result {
                            facts.aliases[res.0 as usize] = facts.aliases[src.0 as usize].clone();
                            facts.val_constraints[res.0 as usize] =
                                facts.val_constraints[src.0 as usize].clone();
                            if let Some(pc) = facts.proven_calls.get(src).cloned() {
                                facts.proven_calls.insert(res, pc);
                            }
                        }
                    }
                    Op::Guard(GuardOp::PromiseBelongs { val, set }) => {
                        facts.establish_relation(eval, *val, *set);
                    }
                    Op::Guard(GuardOp::Promise { cond }) => {
                        refine_ir_result_facts(eval, *cond, true, &def_ops, &mut facts);
                    }
                    Op::Panic { .. } => {
                        path_terminated = true;
                        break;
                    }
                    Op::DynamicCall {
                        callee,
                        unnamed,
                        named,
                        ..
                    } => {
                        let Some(Value::Computation(comp)) =
                            sole_value(&facts.val_constraints[callee.0 as usize]).cloned()
                        else {
                            return false;
                        };
                        if let Computation::Native { id, .. } = comp.as_ref() {
                            if matches!(id, NativeId::ComputePanic | NativeId::SysExit) {
                                let Some(_) =
                                    proof_ir_call_fields(eval, &comp, unnamed, named, &facts)
                                else {
                                    return false;
                                };
                                path_terminated = true;
                                break;
                            }
                            if *id == NativeId::ComputePromise {
                                let Some((_space, fields)) =
                                    proof_ir_call_fields(eval, &comp, unnamed, named, &facts)
                                else {
                                    return false;
                                };
                                for (_, opt_vid) in fields.values() {
                                    if let Some(vid) = opt_vid {
                                        refine_ir_result_facts(
                                            eval, *vid, true, &def_ops, &mut facts,
                                        );
                                    }
                                }
                                continue;
                            }
                        }
                        let Some((space, fields)) =
                            proof_ir_call_fields(eval, &comp, unnamed, named, &facts)
                        else {
                            return false;
                        };
                        if !prove_ir_call_invariant(eval, &space, &fields, &facts) {
                            return false;
                        }
                        if let Some(res) = i.result {
                            facts.proven_calls.insert(res, (comp, fields));
                        }
                    }
                    Op::NativeCall { id, args } => {
                        if matches!(id, NativeId::ComputePanic | NativeId::SysExit) {
                            path_terminated = true;
                            break;
                        }
                        if *id == NativeId::ComputePromise {
                            for (_, vid) in args {
                                refine_ir_result_facts(eval, *vid, true, &def_ops, &mut facts);
                            }
                        }
                    }
                    Op::DirectCall { .. } => {
                        // DirectCall was already verified and devirtualized by `refine_instance`.
                    }
                    Op::SpreadCall { .. } | Op::ImplTrait { .. } | Op::MakeMutual { .. } => {
                        return false;
                    }
                    _ => {}
                }
            }

            if path_terminated {
                continue;
            }

            match &bb.term {
                Terminator::Jump { target: tgt, args } => {
                    let mut next = facts;
                    let tbb = &inst.blocks[tgt.0 as usize];
                    for (bp, arg) in tbb.params.iter().zip(args.iter()) {
                        next.aliases[bp.val.0 as usize] = next.aliases[arg.0 as usize].clone();
                        next.val_constraints[bp.val.0 as usize] =
                            next.val_constraints[arg.0 as usize].clone();
                        if let Some(pc) = next.proven_calls.get(arg).cloned() {
                            next.proven_calls.insert(bp.val, pc);
                        } else {
                            next.proven_calls.remove(&bp.val);
                        }
                    }
                    block_facts.entry(*tgt).or_default().push(next);
                }
                Terminator::Branch {
                    cond,
                    then_bb,
                    then_args,
                    else_bb,
                    else_args,
                } => {
                    let mut yes = facts.clone();
                    refine_ir_result_facts(eval, *cond, true, &def_ops, &mut yes);
                    let tbb = &inst.blocks[then_bb.0 as usize];
                    for (bp, arg) in tbb.params.iter().zip(then_args.iter()) {
                        yes.aliases[bp.val.0 as usize] = yes.aliases[arg.0 as usize].clone();
                        yes.val_constraints[bp.val.0 as usize] =
                            yes.val_constraints[arg.0 as usize].clone();
                        if let Some(pc) = yes.proven_calls.get(arg).cloned() {
                            yes.proven_calls.insert(bp.val, pc);
                        } else {
                            yes.proven_calls.remove(&bp.val);
                        }
                    }
                    block_facts.entry(*then_bb).or_default().push(yes);

                    let mut no = facts;
                    refine_ir_result_facts(eval, *cond, false, &def_ops, &mut no);
                    let ebb = &inst.blocks[else_bb.0 as usize];
                    for (bp, arg) in ebb.params.iter().zip(else_args.iter()) {
                        no.aliases[bp.val.0 as usize] = no.aliases[arg.0 as usize].clone();
                        no.val_constraints[bp.val.0 as usize] =
                            no.val_constraints[arg.0 as usize].clone();
                        if let Some(pc) = no.proven_calls.get(arg).cloned() {
                            no.proven_calls.insert(bp.val, pc);
                        } else {
                            no.proven_calls.remove(&bp.val);
                        }
                    }
                    block_facts.entry(*else_bb).or_default().push(no);
                }
                Terminator::Return(None) => return false,
                Terminator::Return(Some(ret_v)) => {
                    if !verify_ir_return_val(eval, *ret_v, &target, &facts) {
                        return false;
                    }
                }
                Terminator::Unreachable => {}
            }
        }
    }

    true
}

fn merge_ir_result_facts(paths: &[IrResultFacts]) -> IrResultFacts {
    let mut base = paths[0].clone();
    for other in &paths[1..] {
        for (i, a) in base.aliases.iter_mut().enumerate() {
            if *a != other.aliases[i] {
                *a = None;
            }
        }
        base.belonging.retain(|rel| other.belonging.contains(rel));
        base.exact_params
            .retain(|k, v| other.exact_params.get(k).is_some_and(|ov| same(v, ov)));
        for (i, vc) in base.val_constraints.iter_mut().enumerate() {
            *vc = sets::union_ranges(vc.clone(), other.val_constraints[i].clone());
        }
        base.proven_calls.clear();
    }
    base
}

fn refine_ir_result_facts(
    eval: &Evaluator,
    cond: ValId,
    truth: bool,
    def_ops: &HashMap<ValId, &Op>,
    facts: &mut IrResultFacts,
) {
    let Some(op) = def_ops.get(&cond) else {
        return;
    };
    match op {
        Op::Copy(src) => refine_ir_result_facts(eval, *src, truth, def_ops, facts),
        Op::Unary {
            op: crate::syntax::ast::UnaryOp::Not,
            operand,
        } => refine_ir_result_facts(eval, *operand, !truth, def_ops, facts),
        Op::Binary { op, left, right } => {
            if truth && *op == BinaryOp::In {
                facts.establish_relation(eval, *left, *right);
            }
            if (*op == BinaryOp::Eq && truth) || (*op == BinaryOp::Ne && !truth) {
                for (side, other) in [(*left, *right), (*right, *left)] {
                    if let Some(orig) = facts.aliases[side.0 as usize].clone() {
                        if let Some(exact) =
                            sole_value(&facts.val_constraints[other.0 as usize]).cloned()
                        {
                            facts.val_constraints[side.0 as usize] = singleton_set(exact.clone());
                            facts.exact_params.insert(orig, exact);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn verify_ir_return_val(
    eval: &mut Evaluator,
    ret_v: ValId,
    target: &ResultTarget,
    facts: &IrResultFacts,
) -> bool {
    // 1. Direct alias or belonging relation.
    let alias = facts.aliases[ret_v.0 as usize].as_deref();
    let directly_established = match target {
        ResultTarget::Parameter(set) => {
            alias.is_some_and(|value| facts.belonging.iter().any(|(v, s)| v == value && s == set))
        }
        ResultTarget::Singleton(value) => alias == Some(value.as_str()),
        ResultTarget::Fixed(_) => false,
    };
    if directly_established {
        return true;
    }

    // 2. Call-site dependent contract or recursive induction hypothesis.
    if let Some((comp, fields)) = facts.proven_calls.get(&ret_v) {
        if let Some(declaration) = comp.result_constraint() {
            if proves_ir_call_result(eval, &declaration, fields, target, facts) {
                return true;
            }
        }
        if let Some(contract) = comp.declared_constraint() {
            if let Some(defaults) = comp.try_param_defaults() {
                if proves_ir_recursive_call(eval, &contract, fields, &defaults, target, facts) {
                    return true;
                }
            }
        }
    }

    // 3. Fallback: subset check against resolved target.
    if let Some(expected) = resolved_ir_target(target, facts) {
        let range = &facts.val_constraints[ret_v.0 as usize];
        if prove_subset(eval, range, &expected) {
            return true;
        }
    }
    false
}

fn resolved_ir_target(target: &ResultTarget, facts: &IrResultFacts) -> Option<Value> {
    match target {
        ResultTarget::Parameter(name) => facts.original_set(name),
        ResultTarget::Singleton(name) => facts.original_set(name).map(singleton_set),
        ResultTarget::Fixed(set) => Some(set.clone()),
    }
}

fn proof_ir_call_fields(
    eval: &mut Evaluator,
    comp: &Computation,
    unnamed: &[ValId],
    named: &[(String, ValId)],
    facts: &IrResultFacts,
) -> Option<(Rc<Shape>, IrProofFields)> {
    let space = comp.try_param_space()?;
    let defaults = comp.try_param_defaults()?;
    let order = comp.try_param_order()?;
    let mut supplied: BTreeMap<String, ValId> = BTreeMap::new();
    for (name, vid) in named {
        if !space.fields.contains_key(name) || supplied.insert(name.clone(), *vid).is_some() {
            return None;
        }
    }
    let remaining: Vec<_> = order
        .into_iter()
        .filter(|name| !supplied.contains_key(name))
        .collect();
    if unnamed.len() > remaining.len() {
        return None;
    }
    supplied.extend(remaining.into_iter().zip(unnamed.iter().copied()));
    let mut completed = BTreeMap::new();
    for (name, constraint) in &space.fields {
        let vid = supplied.get(name).copied();
        let range = match vid {
            Some(v) => facts.val_constraints[v.0 as usize].clone(),
            None => singleton_set(defaults.0.get(name)?.clone()),
        };
        if !prove_subset(eval, &range, constraint) {
            return None;
        }
        completed.insert(name.clone(), (range, vid));
    }
    Some((space, completed))
}

fn prove_ir_call_invariant(
    eval: &mut Evaluator,
    space: &Shape,
    fields: &IrProofFields,
    facts: &IrResultFacts,
) -> bool {
    let Some(predicate) = &space.predicate else {
        return true;
    };
    let Some((value, set)) = parameter_belonging(eval, predicate) else {
        return false;
    };
    let (Some((value_range, value_vid)), Some((set_range, set_vid))) =
        (fields.get(&value), fields.get(&set))
    else {
        return false;
    };
    if let (Some(vv), Some(sv)) = (
        value_vid.and_then(|v| facts.aliases[v.0 as usize].as_deref()),
        set_vid.and_then(|v| facts.aliases[v.0 as usize].as_deref()),
    ) {
        if facts.belonging.iter().any(|(v, s)| v == vv && s == sv) {
            return true;
        }
    }
    sole_value(set_range).is_some_and(|set| prove_subset(eval, value_range, set))
}

fn proves_ir_call_result(
    eval: &mut Evaluator,
    declaration: &ResultConstraint,
    fields: &IrProofFields,
    target: &ResultTarget,
    facts: &IrResultFacts,
) -> bool {
    let actual = match declaration {
        ResultConstraint::Fixed(set) => Some(set.clone()),
        ResultConstraint::Dependent(result) => {
            let correlation = match target {
                ResultTarget::Parameter(expected) => result
                    .direct_parameter()
                    .map(|p| (p.to_string(), expected.as_str())),
                ResultTarget::Singleton(expected) => {
                    singleton_result_parameter(eval, result).map(|p| (p, expected.as_str()))
                }
                ResultTarget::Fixed(_) => None,
            };
            if let Some((field, expected)) = correlation {
                if let Some((range, vid)) = fields.get(&field) {
                    if vid.and_then(|v| facts.aliases[v.0 as usize].as_deref()) == Some(expected)
                        || sole_value(range)
                            .zip(facts.original_set(expected))
                            .is_some_and(|(a, b)| same(a, &b))
                    {
                        return true;
                    }
                }
            }
            let exact = Record(
                fields
                    .iter()
                    .filter_map(|(name, (range, _))| {
                        sole_value(range)
                            .cloned()
                            .map(|value| (name.clone(), value))
                    })
                    .collect(),
            );
            result_constant(eval, result, &exact)
        }
    };
    actual
        .zip(resolved_ir_target(target, facts))
        .is_some_and(|(actual, expected)| prove_subset(eval, &actual, &expected))
}

fn proves_ir_recursive_call(
    eval: &mut Evaluator,
    contract: &Value,
    fields: &IrProofFields,
    defaults: &Record,
    target: &ResultTarget,
    facts: &IrResultFacts,
) -> bool {
    match contract {
        Value::Signature(signature) => {
            let Some(result) = &signature.result else {
                return false;
            };
            if !fields.iter().all(|(name, (range, _))| {
                if let Some(constraint) = signature.input.fields.get(name) {
                    prove_subset(eval, range, constraint)
                } else {
                    sole_value(range)
                        .zip(defaults.0.get(name))
                        .is_some_and(|(a, b)| same(a, b))
                }
            }) || !signature
                .input
                .fields
                .keys()
                .all(|name| fields.contains_key(name))
                || !prove_ir_call_invariant(eval, &signature.input, fields, facts)
            {
                return false;
            }
            let projected = fields
                .iter()
                .filter(|(name, _)| signature.input.fields.contains_key(*name))
                .map(|(name, field)| (name.clone(), field.clone()))
                .collect();
            proves_ir_call_result(eval, result, &projected, target, facts)
        }
        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Intersection(a, b) => {
                proves_ir_recursive_call(eval, a, fields, defaults, target, facts)
                    || proves_ir_recursive_call(eval, b, fields, defaults, target, facts)
            }
            _ => false,
        },
        _ => false,
    }
}

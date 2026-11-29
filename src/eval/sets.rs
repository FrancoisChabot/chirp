use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::stability::StabilityMode;
use crate::eval::{analysis, call, Completion, Evaluator, Signal};
use crate::model::{
    same, same_nature, ChirpInt, CodePoint, ComposedSet, EnumValue, EnumeratedSet, FiniteValue,
    Nature, RangeBound, RangeSet, Record, Shape, StructDef, Trait, TupleShape, Value,
};

/// Result of a conservative `belongs_range` query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BelongsRange {
    AlwaysTrue,
    AlwaysFalse,
    Unknown,
}

impl BelongsRange {
    pub fn to_value(self) -> Value {
        let items = match self {
            BelongsRange::AlwaysTrue => vec![Value::Bool(true)],
            BelongsRange::AlwaysFalse => vec![Value::Bool(false)],
            BelongsRange::Unknown => vec![Value::Bool(true), Value::Bool(false)],
        };
        Value::EnumeratedSet(Rc::new(EnumeratedSet(items)))
    }

    pub fn from_value(eval: &Evaluator, v: &Value, span: Option<Span>) -> Result<Self, Signal> {
        let Value::EnumeratedSet(es) = v else {
            return Err(eval.trap_error(
                format!(
                    "`belongs_range` must yield an enumerated set, got {}",
                    v.nature()
                ),
                span,
            ));
        };
        let mut has_t = false;
        let mut has_f = false;
        for elem in &es.0 {
            match elem {
                Value::Bool(true) => has_t = true,
                Value::Bool(false) => has_f = true,
                _ => {
                    return Err(eval.trap_error(
                        "`belongs_range` result must be a subset of `{true, false}`",
                        span,
                    ));
                }
            }
        }
        match (has_t, has_f) {
            (true, false) => Ok(BelongsRange::AlwaysTrue),
            (false, true) => Ok(BelongsRange::AlwaysFalse),
            (true, true) => Ok(BelongsRange::Unknown),
            (false, false) => Err(eval.trap_error(
                "`belongs_range` must yield `{true}`, `{false}`, or `{true, false}` (got `{}`)",
                span,
            )),
        }
    }
}

pub fn is_universal_or_nature(eval: &Evaluator, v: &Value) -> bool {
    matches!(v, Value::UniversalSet | Value::Nature(Nature::Nature)) || is_universal_value(eval, v)
}

pub fn is_universal_value(_eval: &Evaluator, v: &Value) -> bool {
    matches!(v, Value::UniversalSet)
}

/// Checks whether `v` is a valid set in the current environment (`v ∈ _Set`).
pub fn is_set(eval: &Evaluator, v: &Value) -> bool {
    let nat = v.nature();
    if let Some(set_trait) = &eval.registry.set_trait {
        return eval.registry.implements(set_trait, &nat);
    }
    // Pre-bootstrap set natures:
    nat.is_builtin_set_nature()
        || matches!(nat, Nature::Nature | Nature::Trait)
        || matches!(v, Value::UniversalSet)
}

pub fn require_set(eval: &Evaluator, v: &Value, span: Option<Span>) -> Result<(), Signal> {
    if is_set(eval, v) {
        Ok(())
    } else {
        Err(eval.trap_error(
            format!("expected a set, got value of nature {}", v.nature()),
            span,
        ))
    }
}

/// Evaluates `candidate ∈ set` under the current [`StabilityTracker`] mode.
pub fn belongs(
    eval: &mut Evaluator,
    candidate: &Value,
    set: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    require_set(eval, set, span)?;

    if eval.belongs_depth > eval.config.max_call_depth {
        return Err(eval.trap_error(
            "maximum belonging evaluation depth exceeded (possible non-terminating predicate set)",
            span,
        ));
    }
    eval.belongs_depth += 1;
    let res = belongs_inner(eval, candidate, set, span);
    eval.belongs_depth -= 1;
    res
}

fn belongs_inner(
    eval: &mut Evaluator,
    candidate: &Value,
    set: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    match set {
        Value::UniversalSet => Ok(true),
        Value::Nature(target_nat) => Ok(same_nature(&candidate.nature(), target_nat)),
        Value::Trait(tr) => Ok(check_trait_belongs(eval, tr, &candidate.nature())),
        Value::EnumeratedSet(es) => Ok(es.contains(candidate)),
        Value::Shape(sh) => belongs_shape(eval, candidate, sh, span),
        Value::TupleShape(ts) => belongs_tuple_shape(eval, candidate, ts, span),
        Value::SeqOfSet(sos) => belongs_seq_of(eval, candidate, &sos.0, span),
        Value::PredicateSet(ps) => {
            let mut fields = BTreeMap::new();
            fields.insert(ps.field_name().to_string(), candidate.clone());
            let rec = Value::Record(Rc::new(Record(fields)));
            belongs_shape(eval, &rec, &ps.shape, span)
        }
        Value::ComposedSet(cs) => belongs_composed(eval, candidate, cs, span),
        Value::RangeSet(rs) => belongs_range_set(eval, candidate, rs, span),
        Value::StructInputSet(def) => belongs_struct_input(eval, candidate, &def.0, span),
        Value::Signature(sig) => analysis::check_signature_belongs(eval, candidate, sig, span),
        Value::DerefSet(ds) => belongs_deref_set(eval, candidate, &ds.0, span),
        Value::LabelSet(ls) => Ok(matches!(candidate, Value::EnumValue(ev) if ev.symbol == ls.0)),
        Value::RecursiveSet(rs) => belongs_recursive_set(eval, candidate, rs, span),
        other => {
            // User-defined `_Set` implementation (or `_any` after registration).
            if let Some(set_trait) = eval.registry.set_trait.clone() {
                let nat = other.nature();
                if let Some(impl_sv) = eval.registry.get_implementation(&set_trait, &nat) {
                    if let Some(belongs_fn) = impl_sv.members.get("belongs") {
                        let mut args = BTreeMap::new();
                        args.insert("self".to_string(), other.clone());
                        args.insert("v".to_string(), candidate.clone());
                        let rec = Value::Record(Rc::new(Record(args)));
                        let res = call::invoke_value_direct(eval, belongs_fn, rec, span)?;
                        return match res {
                            Completion::Value(Value::Bool(b)) => Ok(b),
                            Completion::Value(v) => Err(eval.trap_error(
                                format!("`_Set.belongs` must return a bool, got {}", v.nature()),
                                span,
                            )),
                            Completion::NoValue => Err(eval.trap_error(
                                "`_Set.belongs` completed without returning a bool",
                                span,
                            )),
                        };
                    }
                }
            }
            Err(eval.trap_error(
                format!("value of nature {} is not a set", other.nature()),
                span,
            ))
        }
    }
}

#[inline(never)]
fn belongs_recursive_set(
    eval: &mut Evaluator,
    candidate: &Value,
    rs: &crate::model::RecursiveSet,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let target = rs.try_target().ok_or_else(|| {
        eval.trap_error(
            "cannot evaluate belonging on unresolved recursive set during Phase 1",
            span,
        )
    })?;
    belongs(eval, candidate, &target, span)
}

pub fn check_trait_belongs(eval: &mut Evaluator, tr: &Rc<Trait>, cand_nat: &Nature) -> bool {
    if eval.registry.implements(tr, cand_nat) {
        true
    } else {
        if !eval.registry.is_pair_absence_permanent(tr, cand_nat) {
            eval.stability.record_open_absence(tr);
        }
        false
    }
}

fn belongs_deref_set(
    eval: &mut Evaluator,
    candidate: &Value,
    target_set: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let Some(deref_trait) = eval.registry.dereferenceable_trait.clone() else {
        return Err(eval.trap_error("`_Dereferenceable` trait is not registered", span));
    };
    let nat = candidate.nature();
    if !check_trait_belongs(eval, &deref_trait, &nat) {
        return Ok(false);
    }
    let Some(impl_sv) = eval.registry.get_implementation(&deref_trait, &nat) else {
        return Ok(false);
    };
    let can_fn = impl_sv
        .members
        .get("can_deref")
        .ok_or_else(|| {
            eval.trap_error(
                "`_Dereferenceable` implementation missing `can_deref`",
                span,
            )
        })?
        .clone();
    let mut args = BTreeMap::new();
    args.insert("self".to_string(), candidate.clone());
    let arg_rec = Value::Record(Rc::new(Record(args)));
    let can_ok = match call::invoke_value_direct(eval, &can_fn, arg_rec.clone(), span)? {
        Completion::Value(Value::Bool(b)) => b,
        Completion::Value(other) => {
            return Err(eval.trap_error(
                format!(
                    "`_Dereferenceable.can_deref` must return a bool, got {}",
                    other.nature()
                ),
                span,
            ));
        }
        Completion::NoValue => {
            return Err(eval.trap_error(
                "`_Dereferenceable.can_deref` completed without returning a bool",
                span,
            ));
        }
    };
    if !can_ok {
        return Ok(false);
    }
    let deref_fn = impl_sv
        .members
        .get("deref")
        .ok_or_else(|| eval.trap_error("`_Dereferenceable` implementation missing `deref`", span))?
        .clone();
    let target = match call::invoke_value_direct(eval, &deref_fn, arg_rec, span)? {
        Completion::Value(v) => v,
        Completion::NoValue => {
            return Err(eval.trap_error(
                "`_Dereferenceable.deref` completed without yielding a value",
                span,
            ));
        }
    };
    belongs(eval, &target, target_set, span)
}

fn belongs_shape(
    eval: &mut Evaluator,
    candidate: &Value,
    sh: &Shape,
    span: Option<Span>,
) -> Result<bool, Signal> {
    check_shape(eval, candidate, sh, span, false)
}

pub fn validate_belonging(
    eval: &mut Evaluator,
    candidate: &Value,
    set: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let revision = eval.registry.revision();
    let transient = eval.stability.mode() == StabilityMode::TransientPredicate;
    if let Some(fact) = eval.env.facts().find(|f| {
        f.revision == revision
            && (f.stable || transient)
            && same(&f.candidate, candidate)
            && same(&f.set, set)
    }) {
        // A transient binding can use current-state evidence. Preserve its
        // dependency if this validation itself runs inside a promised test.
        if !fact.stable {
            eval.stability.absence_observations += 1;
        }
        return Ok(true);
    }
    // A current-state fact with an observed open absence still needs the
    // ordinary strict stability check before making a persistent commitment.
    belongs(eval, candidate, set, span)
}

/// Validate completed arguments with the ordinary shape nesting limit.
pub fn validate_shape(eval: &mut Evaluator, candidate: &Value, sh: &Shape, span: Option<Span>) -> Result<bool, Signal> {
    if eval.belongs_depth > eval.config.max_call_depth {
        return Err(eval.trap_error(
            "maximum belonging evaluation depth exceeded (possible non-terminating predicate set)", span,
        ));
    }
    eval.belongs_depth += 1;
    let result = check_shape(eval, candidate, sh, span, true);
    eval.belongs_depth -= 1;
    result
}

fn check_shape(
    eval: &mut Evaluator,
    candidate: &Value,
    sh: &Shape,
    span: Option<Span>,
    validate_fields: bool,
) -> Result<bool, Signal> {
    // Step 1: candidate must be a Record or StructValue.
    let get_field = |name: &str| -> Option<&Value> {
        match candidate {
            Value::Record(r) => r.0.get(name),
            Value::StructValue(sv) => sv.members.get(name),
            _ => None,
        }
    };
    if !matches!(candidate, Value::Record(_) | Value::StructValue(_)) {
        return Ok(false);
    }

    // Step 2: check all declared field identifiers exist BEFORE testing any constraints.
    for key in sh.fields.keys() {
        if get_field(key).is_none() {
            return Ok(false);
        }
    }

    // In CurrentRegistry mode, if a shape has a whole-record predicate, its field constraints
    // and predicate invocation run under TransientPredicate.
    let pushed_transient =
        if sh.predicate.is_some() && eval.stability.mode() == StabilityMode::CurrentRegistry {
            eval.stability.push(StabilityMode::TransientPredicate);
            true
        } else {
            false
        };

    let outcome = (|| -> Result<bool, Signal> {
        // Step 3: test declared fields in canonical lexicographical order (`BTreeMap`).
        for (key, constraint) in &sh.fields {
            let val = get_field(key).unwrap();
            let check = if validate_fields {
                validate_belonging
            } else {
                belongs
            };
            if !check(eval, val, constraint, span)? {
                return Ok(false);
            }
        }
        // Step 4: invoke whole-record predicate on exact-field projected record.
        if let Some(pred) = &sh.predicate {
            let mut projected = BTreeMap::new();
            for key in sh.fields.keys() {
                projected.insert(key.clone(), get_field(key).unwrap().clone());
            }
            let rec = Value::Record(Rc::new(Record(projected)));
            let res = call::invoke_computation_raw(eval, pred, rec, span)?;
            match res {
                Completion::Value(Value::Bool(b)) => Ok(b),
                Completion::Value(other) => Err(eval.trap_error(
                    format!("shape predicate must yield a bool, got {}", other.nature()),
                    span,
                )),
                Completion::NoValue => {
                    Err(eval.trap_error("shape predicate completed without yielding a bool", span))
                }
            }
        } else {
            Ok(true)
        }
    })();

    if pushed_transient {
        let _ = eval.stability.pop();
    }
    outcome
}

fn belongs_composed(
    eval: &mut Evaluator,
    candidate: &Value,
    cs: &ComposedSet,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let cur_mode = eval.stability.mode();
    match cs {
        ComposedSet::Union(a, b) => {
            eval.stability.push(cur_mode);
            let res_a = belongs(eval, candidate, a, span);
            let frame_a = eval.stability.pop();
            match res_a? {
                true => {
                    if frame_a.open_absences.is_empty() {
                        Ok(true)
                    } else if cur_mode == StabilityMode::Strict && is_pure_builtin_check(b) {
                        // In Strict mode, if the right branch proves stability without altering
                        // runtime behavior for pure built-in sets, check it too (e.g., `(~T) ∪ int`).
                        eval.stability.push(cur_mode);
                        let res_b = belongs(eval, candidate, b, span);
                        let frame_b = eval.stability.pop();
                        if res_b? && frame_b.open_absences.is_empty() {
                            Ok(true)
                        } else {
                            eval.stability.merge_absences(frame_a.open_absences);
                            Ok(true)
                        }
                    } else {
                        eval.stability.merge_absences(frame_a.open_absences);
                        Ok(true)
                    }
                }
                false => {
                    // `a` did not hold; if `b` holds cleanly without open absences, `a ∪ b` holds
                    // in every permitted extension (e.g., `T ∪ int`).
                    belongs(eval, candidate, b, span)
                }
            }
        }
        ComposedSet::Intersection(a, b) => {
            if !belongs(eval, candidate, a, span)? {
                return Ok(false);
            }
            belongs(eval, candidate, b, span)
        }
        ComposedSet::Complement(s) => {
            let inner = belongs(eval, candidate, s, span)?;
            Ok(!inner)
        }
    }
}

fn belongs_tuple_shape(
    eval: &mut Evaluator,
    candidate: &Value,
    ts: &TupleShape,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let Value::Seq(items) = candidate else {
        return Ok(false);
    };
    if items.len() != ts.0.len() {
        return Ok(false);
    }
    for (item, constraint) in items.iter().zip(ts.0.iter()) {
        if !belongs(eval, item, constraint, span)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn belongs_seq_of(
    eval: &mut Evaluator,
    candidate: &Value,
    elem_constraint: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let Value::Seq(items) = candidate else {
        return Ok(false);
    };
    for item in items.iter() {
        if !belongs(eval, item, elem_constraint, span)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_pure_builtin_check(v: &Value) -> bool {
    matches!(
        v,
        Value::Nature(_)
            | Value::EnumeratedSet(_)
            | Value::RangeSet(_)
            | Value::LabelSet(_)
            | Value::UniversalSet
    )
}

fn belongs_range_set(
    eval: &mut Evaluator,
    candidate: &Value,
    rs: &RangeSet,
    span: Option<Span>,
) -> Result<bool, Signal> {
    if !same_nature(&candidate.nature(), &rs.bound_nature()) {
        return Ok(false);
    }
    if let Some(lo) = &rs.lower {
        let ord = orderable_cmp(eval, candidate, &lo.value, span)?;
        let ok = if lo.inclusive {
            ord != Ordering::Less
        } else {
            ord == Ordering::Greater
        };
        if !ok {
            return Ok(false);
        }
    }
    if let Some(hi) = &rs.upper {
        let ord = orderable_cmp(eval, candidate, &hi.value, span)?;
        let ok = if hi.inclusive {
            ord != Ordering::Greater
        } else {
            ord == Ordering::Less
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}

fn belongs_struct_input(
    eval: &mut Evaluator,
    candidate: &Value,
    def: &StructDef,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let shape = def.try_shape().ok_or_else(|| {
        eval.trap_error(
            "cannot inspect unresolved recursive struct-definition during Phase 1",
            span,
        )
    })?;
    let defaults = def.try_defaults().ok_or_else(|| {
        eval.trap_error(
            "cannot inspect unresolved recursive struct-definition during Phase 1",
            span,
        )
    })?;
    if def.is_validating() {
        return Err(eval.trap_error("cyclic validation of recursive struct-definition", span));
    }
    let Value::Record(rec) = candidate else {
        return Ok(false);
    };
    // Unknown field check
    for key in rec.0.keys() {
        if !shape.fields.contains_key(key) {
            return Ok(false);
        }
    }
    // Build completed record
    let mut completed = BTreeMap::new();
    for key in shape.fields.keys() {
        if let Some(val) = rec.0.get(key) {
            completed.insert(key.clone(), val.clone());
        } else if let Some(dval) = defaults.0.get(key) {
            completed.insert(key.clone(), dval.clone());
        } else {
            return Ok(false);
        }
    }
    belongs_shape(
        eval,
        &Value::Record(Rc::new(Record(completed))),
        &shape,
        span,
    )
}

/// Built-in and user-defined `_Orderable` comparison (`int`, `char`, and `_Orderable` trait dispatch).
pub fn orderable_cmp(
    eval: &mut Evaluator,
    a: &Value,
    b: &Value,
    span: Option<Span>,
) -> Result<Ordering, Signal> {
    if !same_nature(&a.nature(), &b.nature()) {
        return Err(eval.trap_error(
            format!(
                "ordered comparison requires values of the same nature, got {} and {}",
                a.nature(),
                b.nature()
            ),
            span,
        ));
    }

    match (a, b) {
        (Value::Int(x), Value::Int(y)) if is_orderable_nature(eval, &Nature::Int) => {
            return Ok(x.cmp(y));
        }
        (Value::Char(x), Value::Char(y)) if is_orderable_nature(eval, &Nature::Char) => {
            return Ok(x.cmp(y));
        }
        (Value::String(x), Value::String(y)) if is_orderable_nature(eval, &Nature::String) => {
            return Ok(x.cmp(y));
        }
        _ => {}
    }

    let nat = a.nature();
    if let Some(ord_trait) = eval.registry.orderable_trait.clone() {
        if let Some(impl_sv) = eval.registry.get_implementation(&ord_trait, &nat) {
            let le_fn = impl_sv
                .members
                .get("le")
                .ok_or_else(|| eval.trap_error("`_Orderable` implementation missing `le`", span))?
                .clone();

            let ab = invoke_orderable_le(eval, &le_fn, a, b, span)?;
            let ba = invoke_orderable_le(eval, &le_fn, b, a, span)?;

            if same(a, b) {
                if !ab || !ba {
                    return Err(eval.trap_error(
                        "obligation violation: `_Orderable.le` returned `false` on values that are the same",
                        span,
                    ));
                }
                return Ok(Ordering::Equal);
            }

            return match (ab, ba) {
                (true, false) => Ok(Ordering::Less),
                (false, true) => Ok(Ordering::Greater),
                (true, true) => Err(eval.trap_error(
                    "obligation violation: `_Orderable.le` violated antisymmetry (`a <= b` and `b <= a` both held for non-same values)",
                    span,
                )),
                (false, false) => Err(eval.trap_error(
                    "obligation violation: `_Orderable.le` violated totality (neither `a <= b` nor `b <= a` held)",
                    span,
                )),
            };
        }
    }

    Err(eval.trap_error(
        format!("nature {nat} does not implement `_Orderable`"),
        span,
    ))
}

fn invoke_orderable_le(
    eval: &mut Evaluator,
    le_fn: &Value,
    left: &Value,
    right: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let mut args = BTreeMap::new();
    args.insert("left".to_string(), left.clone());
    args.insert("right".to_string(), right.clone());
    let rec = Value::Record(Rc::new(Record(args)));
    match call::invoke_value_direct(eval, le_fn, rec, span)? {
        Completion::Value(Value::Bool(b)) => Ok(b),
        Completion::Value(other) => Err(eval.trap_error(
            format!("`_Orderable.le` must return a bool, got {}", other.nature()),
            span,
        )),
        Completion::NoValue => {
            Err(eval.trap_error("`_Orderable.le` completed without returning a bool", span))
        }
    }
}

pub fn is_orderable_nature(eval: &Evaluator, nat: &Nature) -> bool {
    if let Some(ord_trait) = &eval.registry.orderable_trait {
        eval.registry.implements(ord_trait, nat)
    } else {
        matches!(nat, Nature::Int | Nature::Char | Nature::String)
    }
}

/// Sound over-approximation of the natures possibly present in `set` (`_natures_in_set`).
pub fn natures_in_set(
    eval: &mut Evaluator,
    set: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<Value, Signal> {
    let mut visited = Vec::new();
    natures_in_set_inner(eval, set, budget, span, &mut visited)
}

fn natures_in_set_inner(
    eval: &mut Evaluator,
    set: &Value,
    budget: usize,
    span: Option<Span>,
    visited: &mut Vec<Value>,
) -> Result<Value, Signal> {
    require_set(eval, set, span)?;
    if budget == 0 {
        return Ok(Value::Nature(Nature::Nature));
    }
    match set {
        Value::Nature(n) => Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
            Value::Nature(n.clone()),
        ])))),
        Value::EnumeratedSet(es) => {
            let nats: Vec<Value> = es.0.iter().map(|v| Value::Nature(v.nature())).collect();
            Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                nats,
            ))))
        }
        Value::RangeSet(rs) => Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
            Value::Nature(rs.bound_nature()),
        ])))),
        Value::TupleShape(_) | Value::SeqOfSet(_) => Ok(Value::EnumeratedSet(Rc::new(
            EnumeratedSet(vec![Value::Nature(Nature::Seq)]),
        ))),
        Value::PredicateSet(ps) => {
            natures_in_set_inner(eval, ps.domain(), budget - 1, span, visited)
        }
        Value::RecursiveSet(rs) => {
            let target = rs.try_target().ok_or_else(|| {
                eval.trap_error(
                    "cannot evaluate `_natures_in_set` on unresolved recursive set during Phase 1",
                    span,
                )
            })?;
            if visited.iter().any(|v| same(v, set)) {
                return Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())));
            }
            visited.push(set.clone());
            let res = natures_in_set_inner(eval, &target, budget - 1, span, visited);
            visited.pop();
            res
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) => {
                let na = natures_in_set_inner(eval, a, budget - 1, span, visited)?;
                let nb = natures_in_set_inner(eval, b, budget - 1, span, visited)?;
                match (na, nb) {
                    (Value::EnumeratedSet(sa), Value::EnumeratedSet(sb)) => {
                        let mut merged = sa.0.clone();
                        merged.extend(sb.0.iter().cloned());
                        Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                            merged,
                        ))))
                    }
                    _ => Ok(Value::Nature(Nature::Nature)),
                }
            }
            ComposedSet::Intersection(a, b) => {
                let na = natures_in_set_inner(eval, a, budget - 1, span, visited)?;
                let nb = natures_in_set_inner(eval, b, budget - 1, span, visited)?;
                match (na, nb) {
                    (Value::EnumeratedSet(sa), Value::EnumeratedSet(sb)) => {
                        let kept: Vec<Value> =
                            sa.0.iter().filter(|x| sb.contains(x)).cloned().collect();
                        Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(kept))))
                    }
                    (e @ Value::EnumeratedSet(_), _) => Ok(e),
                    (_, e @ Value::EnumeratedSet(_)) => Ok(e),
                    _ => Ok(Value::Nature(Nature::Nature)),
                }
            }
            ComposedSet::Complement(_) => Ok(Value::Nature(Nature::Nature)),
        },
        Value::Trait(tr) => {
            if eval.registry.is_trait_sealed(tr) {
                let nats: Vec<Value> = eval
                    .registry
                    .implementing_natures(tr)
                    .into_iter()
                    .map(Value::Nature)
                    .collect();
                Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                    nats,
                ))))
            } else {
                Ok(Value::Nature(Nature::Nature))
            }
        }
        Value::DerefSet(_) => {
            if let Some(deref_trait) = &eval.registry.dereferenceable_trait {
                if eval.registry.is_trait_sealed(deref_trait) {
                    let nats: Vec<Value> = eval
                        .registry
                        .implementing_natures(deref_trait)
                        .into_iter()
                        .map(Value::Nature)
                        .collect();
                    return Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                        nats,
                    ))));
                }
            }
            Ok(Value::Nature(Nature::Nature))
        }
        // Shapes, Signatures, LabelSets, UniversalSet, custom sets can contain user-defined structs or arbitrary natures.
        _ => Ok(Value::Nature(Nature::Nature)),
    }
}

/// Verifies the `belongs_range` obligation against `belongs_fn` on small finite `EnumeratedSet`s.
pub fn verify_belongs_range_obligation(
    eval: &mut Evaluator,
    set_val: &Value,
    candidates: &Value,
    br: BelongsRange,
    belongs_fn: &Value,
    span: Option<Span>,
) -> Result<(), Signal> {
    if br == BelongsRange::Unknown {
        return Ok(());
    }
    if let Value::EnumeratedSet(cands) = candidates {
        if analysis::is_terminating(eval, belongs_fn) && cands.0.len() <= 8 {
            let expected = br == BelongsRange::AlwaysTrue;
            for cand in &cands.0 {
                let actual = belongs(eval, cand, set_val, span)?;
                if actual != expected {
                    return Err(eval.trap_error(
                        format!(
                            "obligation violation: `belongs_range` yielded `{{{expected}}}`, but `belongs` on {cand} yielded `{actual}`"
                        ),
                        span,
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Conservative `belongs_range` query bounded by `budget`.
pub fn belongs_range(
    eval: &mut Evaluator,
    set: &Value,
    candidates: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<BelongsRange, Signal> {
    require_set(eval, set, span)?;
    require_set(eval, candidates, span)?;

    if budget == 0 {
        return Ok(BelongsRange::Unknown);
    }
    if let Value::RecursiveSet(rs_cand) = candidates {
        if rs_cand.try_target().is_none() {
            return Err(eval.trap_error(
                "cannot evaluate `belongs_range` on unresolved recursive set during Phase 1",
                span,
            ));
        }
    }
    if let Value::RecursiveSet(rs) = set {
        let target = rs.try_target().ok_or_else(|| {
            eval.trap_error(
                "cannot evaluate `belongs_range` on unresolved recursive set during Phase 1",
                span,
            )
        })?;
        if eval
            .active_belongs_range
            .iter()
            .any(|(s, c)| same(s, set) && same(c, candidates))
        {
            return Ok(BelongsRange::Unknown);
        }
        eval.active_belongs_range
            .push((set.clone(), candidates.clone()));
        let res = belongs_range(eval, &target, candidates, budget - 1, span);
        eval.active_belongs_range.pop();
        return res;
    }

    if candidates.is_empty_enumerated_set() {
        return Ok(BelongsRange::AlwaysFalse);
    }

    // Dispatch to custom `_Set` implementation (skipping built-in set natures, `_nature`, and `_trait` to avoid recursion)
    if let Some(set_trait) = eval.registry.set_trait.clone() {
        let nat = set.nature();
        if !nat.is_builtin_set_nature() && !matches!(nat, Nature::Nature | Nature::Trait) {
            if let Some(impl_sv) = eval.registry.get_implementation(&set_trait, &nat) {
                if let Some(br_fn) = impl_sv.members.get("belongs_range") {
                    let mut args = BTreeMap::new();
                    args.insert("self".to_string(), set.clone());
                    args.insert("candidates".to_string(), candidates.clone());
                    let rec = Value::Record(Rc::new(Record(args)));
                    let res = call::invoke_value_direct(eval, br_fn, rec, span)?;
                    return match res {
                        Completion::Value(v) => {
                            let br = BelongsRange::from_value(eval, &v, span)?;
                            if let Some(b_fn) = impl_sv.members.get("belongs") {
                                verify_belongs_range_obligation(
                                    eval, set, candidates, br, b_fn, span,
                                )?;
                            }
                            Ok(br)
                        }
                        Completion::NoValue => Err(eval.trap_error(
                            "`_Set.belongs_range` completed without yielding a result",
                            span,
                        )),
                    };
                }
            }
        }
    }

    match set {
        Value::UniversalSet => Ok(BelongsRange::AlwaysTrue),
        Value::Nature(target_nat) => {
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            match ns {
                Value::EnumeratedSet(es) => {
                    let has_target = es.contains(&Value::Nature(target_nat.clone()));
                    if !has_target {
                        Ok(BelongsRange::AlwaysFalse)
                    } else if es.0.len() == 1 {
                        Ok(BelongsRange::AlwaysTrue)
                    } else {
                        Ok(BelongsRange::Unknown)
                    }
                }
                _ => Ok(BelongsRange::Unknown),
            }
        }
        Value::Trait(tr) => {
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            match ns {
                Value::EnumeratedSet(es) => {
                    let mut saw_t = false;
                    let mut saw_f = false;
                    for n_val in &es.0 {
                        if let Value::Nature(n) = n_val {
                            if eval.registry.implements(tr, n) {
                                saw_t = true;
                            } else if eval.registry.is_trait_sealed(tr) {
                                saw_f = true;
                            } else {
                                // Open trait absence could become true later; current state saw false
                                saw_f = true;
                            }
                        } else {
                            return Ok(BelongsRange::Unknown);
                        }
                    }
                    match (saw_t, saw_f) {
                        (true, false) => Ok(BelongsRange::AlwaysTrue),
                        (false, true) => Ok(BelongsRange::AlwaysFalse),
                        _ => Ok(BelongsRange::Unknown),
                    }
                }
                _ => Ok(BelongsRange::Unknown),
            }
        }
        Value::EnumeratedSet(es) if es.0.is_empty() => Ok(BelongsRange::AlwaysFalse),
        Value::EnumeratedSet(es) => {
            if let Value::EnumeratedSet(cands) = candidates {
                if cands.0.len() <= budget {
                    let mut saw_t = false;
                    let mut saw_f = false;
                    for c in &cands.0 {
                        if es.contains(c) {
                            saw_t = true;
                        } else {
                            saw_f = true;
                        }
                    }
                    return Ok(match (saw_t, saw_f) {
                        (true, false) => BelongsRange::AlwaysTrue,
                        (false, true) => BelongsRange::AlwaysFalse,
                        _ => BelongsRange::Unknown,
                    });
                }
            }
            Ok(BelongsRange::Unknown)
        }
        Value::RangeSet(rs) => {
            let bound_nat = rs.bound_nature();
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            if let Value::EnumeratedSet(es) = &ns {
                if !es.contains(&Value::Nature(bound_nat.clone())) {
                    return Ok(BelongsRange::AlwaysFalse);
                }
            }
            if let Value::EnumeratedSet(cands) = candidates {
                if cands.0.len() <= budget && is_set_belongs_terminating(eval, set) {
                    let mut saw_t = false;
                    let mut saw_f = false;
                    for c in &cands.0 {
                        if belongs_range_set(eval, c, rs, span)? {
                            saw_t = true;
                        } else {
                            saw_f = true;
                        }
                    }
                    return Ok(match (saw_t, saw_f) {
                        (true, false) => BelongsRange::AlwaysTrue,
                        (false, true) => BelongsRange::AlwaysFalse,
                        _ => BelongsRange::Unknown,
                    });
                }
            }
            if let Value::RangeSet(cand_rs) = candidates {
                if same_nature(&bound_nat, &cand_rs.bound_nature()) {
                    if range_subset_range(eval, cand_rs, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysTrue);
                    }
                    if ranges_disjoint(eval, cand_rs, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysFalse);
                    }
                }
            }
            if let Value::Nature(cand_nat) = candidates {
                if same_nature(cand_nat, &bound_nat) {
                    if try_is_empty_range(eval, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysFalse);
                    }
                    if matches!(cand_nat, Nature::Char) && is_full_char_range(rs) {
                        return Ok(BelongsRange::AlwaysTrue);
                    }
                }
            }
            if let Some(collapsed) = try_collapse_to_range(eval, candidates, span)? {
                if same_nature(&bound_nat, &collapsed.bound_nature()) {
                    if range_subset_range(eval, &collapsed, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysTrue);
                    }
                    if ranges_disjoint(eval, &collapsed, rs, span)? == Some(true) {
                        return Ok(BelongsRange::AlwaysFalse);
                    }
                }
            }
            Ok(BelongsRange::Unknown)
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Complement(inner) => {
                match belongs_range(eval, inner, candidates, budget - 1, span)? {
                    BelongsRange::AlwaysTrue => Ok(BelongsRange::AlwaysFalse),
                    BelongsRange::AlwaysFalse => Ok(BelongsRange::AlwaysTrue),
                    BelongsRange::Unknown => Ok(BelongsRange::Unknown),
                }
            }
            ComposedSet::Union(a, b) => {
                let ra = belongs_range(eval, a, candidates, budget - 1, span)?;
                let rb = belongs_range(eval, b, candidates, budget - 1, span)?;
                match (ra, rb) {
                    (BelongsRange::AlwaysTrue, _) | (_, BelongsRange::AlwaysTrue) => {
                        Ok(BelongsRange::AlwaysTrue)
                    }
                    (BelongsRange::AlwaysFalse, BelongsRange::AlwaysFalse) => {
                        Ok(BelongsRange::AlwaysFalse)
                    }
                    _ => Ok(BelongsRange::Unknown),
                }
            }
            ComposedSet::Intersection(a, b) => {
                let ra = belongs_range(eval, a, candidates, budget - 1, span)?;
                let rb = belongs_range(eval, b, candidates, budget - 1, span)?;
                match (ra, rb) {
                    (BelongsRange::AlwaysFalse, _) | (_, BelongsRange::AlwaysFalse) => {
                        Ok(BelongsRange::AlwaysFalse)
                    }
                    (BelongsRange::AlwaysTrue, BelongsRange::AlwaysTrue) => {
                        Ok(BelongsRange::AlwaysTrue)
                    }
                    _ => Ok(BelongsRange::Unknown),
                }
            }
        },
        Value::PredicateSet(ps) => {
            // If candidates are disjoint from domain, answer is AlwaysFalse; otherwise Unknown.
            let dom_r = belongs_range(eval, ps.domain(), candidates, budget - 1, span)?;
            if dom_r == BelongsRange::AlwaysFalse {
                Ok(BelongsRange::AlwaysFalse)
            } else {
                Ok(BelongsRange::Unknown)
            }
        }
        Value::LabelSet(ls) => {
            if let Value::EnumeratedSet(cands) = candidates {
                if cands.0.len() <= budget {
                    let mut saw_t = false;
                    let mut saw_f = false;
                    for c in &cands.0 {
                        if matches!(c, Value::EnumValue(ev) if ev.symbol == ls.0) {
                            saw_t = true;
                        } else {
                            saw_f = true;
                        }
                    }
                    return Ok(match (saw_t, saw_f) {
                        (true, false) => BelongsRange::AlwaysTrue,
                        (false, true) => BelongsRange::AlwaysFalse,
                        _ => BelongsRange::Unknown,
                    });
                }
            }
            if let Value::Nature(cand_nat) = candidates {
                return Ok(match cand_nat {
                    Nature::Enum(ed) => {
                        if !ed.symbols.contains(&ls.0) {
                            BelongsRange::AlwaysFalse
                        } else if ed.symbols.len() == 1 {
                            BelongsRange::AlwaysTrue
                        } else {
                            BelongsRange::Unknown
                        }
                    }
                    _ => BelongsRange::AlwaysFalse,
                });
            }
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            if let Value::EnumeratedSet(es) = ns {
                let mut saw_possible_match = false;
                let mut all_exact_single = !es.0.is_empty();
                for n_val in &es.0 {
                    match n_val {
                        Value::Nature(Nature::Enum(ed)) if ed.symbols.contains(&ls.0) => {
                            saw_possible_match = true;
                            if ed.symbols.len() != 1 {
                                all_exact_single = false;
                            }
                        }
                        Value::Nature(_) => {
                            all_exact_single = false;
                        }
                        _ => {
                            saw_possible_match = true;
                            all_exact_single = false;
                        }
                    }
                }
                if !saw_possible_match {
                    return Ok(BelongsRange::AlwaysFalse);
                }
                if all_exact_single {
                    return Ok(BelongsRange::AlwaysTrue);
                }
            }
            Ok(BelongsRange::Unknown)
        }
        Value::DerefSet(ds) => belongs_range_deref_set(eval, set, &ds.0, candidates, budget, span),
        Value::SeqOfSet(sos) => {
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            if let Value::EnumeratedSet(es) = &ns {
                if !es.contains(&Value::Nature(Nature::Seq)) {
                    return Ok(BelongsRange::AlwaysFalse);
                }
            }
            match candidates {
                Value::TupleShape(ts) => {
                    let mut all_true = true;
                    for c in &ts.0 {
                        match belongs_range(eval, &sos.0, c, budget - 1, span)? {
                            BelongsRange::AlwaysFalse => return Ok(BelongsRange::AlwaysFalse),
                            BelongsRange::AlwaysTrue => {}
                            BelongsRange::Unknown => all_true = false,
                        }
                    }
                    Ok(if all_true {
                        BelongsRange::AlwaysTrue
                    } else {
                        BelongsRange::Unknown
                    })
                }
                Value::SeqOfSet(other) => {
                    if try_subset(eval, &other.0, &sos.0, budget - 1, span)? == Some(true) {
                        Ok(BelongsRange::AlwaysTrue)
                    } else {
                        Ok(BelongsRange::Unknown)
                    }
                }
                Value::Nature(Nature::Seq) => {
                    if try_subset(eval, &Value::UniversalSet, &sos.0, budget - 1, span)?
                        == Some(true)
                    {
                        Ok(BelongsRange::AlwaysTrue)
                    } else {
                        Ok(BelongsRange::Unknown)
                    }
                }
                _ => Ok(BelongsRange::Unknown),
            }
        }
        Value::TupleShape(_) => {
            let ns = natures_in_set(eval, candidates, budget - 1, span)?;
            if let Value::EnumeratedSet(es) = &ns {
                if !es.contains(&Value::Nature(Nature::Seq)) {
                    return Ok(BelongsRange::AlwaysFalse);
                }
            }
            Ok(BelongsRange::Unknown)
        }
        _ => Ok(BelongsRange::Unknown),
    }
}

fn collect_deref_constraints(set: &Value, out_targets: &mut Vec<Value>, not_any: &mut bool) {
    match set {
        Value::DerefSet(ds) => out_targets.push(ds.0.clone()),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                collect_deref_constraints(a, out_targets, not_any);
                collect_deref_constraints(b, out_targets, not_any);
            }
            ComposedSet::Complement(inner) => {
                if let Value::DerefSet(ds) = inner {
                    if is_universal_value_static(&ds.0) {
                        *not_any = true;
                    }
                }
            }
            ComposedSet::Union(_, _) => {}
        },
        _ => {}
    }
}

fn is_universal_value_static(v: &Value) -> bool {
    matches!(v, Value::UniversalSet)
}

fn deref_element_terminating(eval: &Evaluator, cand: &Value, target_set: &Value) -> bool {
    if !is_set_belongs_terminating(eval, target_set) {
        return false;
    }
    let Some(deref_trait) = &eval.registry.dereferenceable_trait else {
        return false;
    };
    let nat = cand.nature();
    let Some(impl_sv) = eval.registry.get_implementation(deref_trait, &nat) else {
        return true;
    };
    impl_sv
        .members
        .get("can_deref")
        .is_some_and(|f| analysis::is_terminating(eval, f))
        && impl_sv
            .members
            .get("deref")
            .is_some_and(|f| analysis::is_terminating(eval, f))
}

fn belongs_range_deref_set(
    eval: &mut Evaluator,
    full_set: &Value,
    target_set: &Value,
    candidates: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<BelongsRange, Signal> {
    if let Value::EnumeratedSet(cands) = candidates {
        if cands.0.len() <= budget
            && cands
                .0
                .iter()
                .all(|c| deref_element_terminating(eval, c, target_set))
        {
            let mut saw_t = false;
            let mut saw_f = false;
            for c in &cands.0 {
                if belongs(eval, c, full_set, span)? {
                    saw_t = true;
                } else {
                    saw_f = true;
                }
            }
            return Ok(match (saw_t, saw_f) {
                (true, false) => BelongsRange::AlwaysTrue,
                (false, true) => BelongsRange::AlwaysFalse,
                _ => BelongsRange::Unknown,
            });
        }
    }

    let mut deref_targets = Vec::new();
    let mut not_any = false;
    collect_deref_constraints(candidates, &mut deref_targets, &mut not_any);
    if not_any {
        return Ok(BelongsRange::AlwaysFalse);
    }
    if !deref_targets.is_empty() {
        let mut combined_target = deref_targets[0].clone();
        for t in &deref_targets[1..] {
            combined_target = Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                combined_target,
                t.clone(),
            )));
        }
        let br = belongs_range(eval, target_set, &combined_target, budget - 1, span)?;
        if br != BelongsRange::Unknown {
            return Ok(br);
        }
    }

    let Some(deref_trait) = eval.registry.dereferenceable_trait.clone() else {
        return Ok(BelongsRange::Unknown);
    };
    let ns = natures_in_set(eval, candidates, budget - 1, span)?;
    let Value::EnumeratedSet(nat_es) = ns else {
        return Ok(BelongsRange::Unknown);
    };
    if nat_es.0.is_empty() {
        return Ok(BelongsRange::AlwaysFalse);
    }

    let mut saw_true = false;
    let mut saw_false = false;
    for n_val in &nat_es.0 {
        let Value::Nature(nat) = n_val else {
            return Ok(BelongsRange::Unknown);
        };
        let Some(impl_sv) = eval.registry.get_implementation(&deref_trait, nat) else {
            saw_false = true;
            continue;
        };
        let cand_n = if nat_es.0.len() == 1 {
            candidates.clone()
        } else {
            Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                candidates.clone(),
                Value::Nature(nat.clone()),
            )))
        };
        let mut fields = BTreeMap::new();
        fields.insert("self".to_string(), cand_n);
        let arg_shape = Value::Shape(Rc::new(Shape {
            fields,
            predicate: None,
        }));

        let (can_true, can_false) = if let Some(can_fn) = impl_sv.members.get("can_deref").cloned()
        {
            let can_range = analysis::callable_value_result_space(eval, &can_fn, &arg_shape, 8);
            match &can_range {
                Value::EnumeratedSet(es) => (
                    es.contains(&Value::Bool(true)),
                    es.contains(&Value::Bool(false)),
                ),
                _ => (true, true),
            }
        } else {
            (true, true)
        };

        if can_false {
            saw_false = true;
        }
        if can_true {
            let mut t_set = if let Some(deref_fn) = impl_sv.members.get("deref").cloned() {
                analysis::callable_value_result_space(eval, &deref_fn, &arg_shape, 8)
            } else {
                Value::UniversalSet
            };
            for dt in &deref_targets {
                t_set = if is_universal_value(eval, &t_set) {
                    dt.clone()
                } else {
                    Value::ComposedSet(Rc::new(ComposedSet::Intersection(t_set, dt.clone())))
                };
            }
            match belongs_range(eval, target_set, &t_set, budget - 1, span)? {
                BelongsRange::AlwaysTrue => saw_true = true,
                BelongsRange::AlwaysFalse => saw_false = true,
                BelongsRange::Unknown => {
                    saw_true = true;
                    saw_false = true;
                }
            }
        }
        if saw_true && saw_false {
            return Ok(BelongsRange::Unknown);
        }
    }

    Ok(match (saw_true, saw_false) {
        (true, false) => BelongsRange::AlwaysTrue,
        (false, true) => BelongsRange::AlwaysFalse,
        (false, false) => BelongsRange::AlwaysFalse,
        (true, true) => BelongsRange::Unknown,
    })
}

pub fn is_enumerable(eval: &Evaluator, set: &Value) -> bool {
    match set {
        Value::EnumeratedSet(_)
        | Value::Nature(Nature::Bool)
        | Value::Nature(Nature::Int)
        | Value::Nature(Nature::Char)
        | Value::Nature(Nature::Enum(_))
        | Value::Nature(Nature::Finite(_)) => true,
        Value::RangeSet(rs) => matches!(rs.bound_nature(), Nature::Int | Nature::Char),
        Value::PredicateSet(ps) => is_enumerable(eval, ps.domain()),
        Value::TupleShape(ts) => ts.0.is_empty(),
        Value::SeqOfSet(sos) => sos.0.is_empty_enumerated_set(),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) => is_enumerable(eval, a) && is_enumerable(eval, b),
            ComposedSet::Intersection(a, b) => {
                is_finite(eval, a) && is_enumerable(eval, a)
                    || is_finite(eval, b) && is_enumerable(eval, b)
            }
            ComposedSet::Complement(_) => false,
        },
        _ => false,
    }
}

pub fn is_finite(eval: &Evaluator, set: &Value) -> bool {
    match set {
        Value::EnumeratedSet(_)
        | Value::Nature(Nature::Bool)
        | Value::Nature(Nature::Char)
        | Value::Nature(Nature::Enum(_))
        | Value::Nature(Nature::Finite(_)) => true,
        Value::RangeSet(rs) => match rs.bound_nature() {
            Nature::Char => true,
            Nature::Int => rs.is_two_bounded(),
            _ => false,
        },
        Value::PredicateSet(ps) => is_finite(eval, ps.domain()),
        Value::TupleShape(ts) => ts.0.is_empty(),
        Value::SeqOfSet(sos) => sos.0.is_empty_enumerated_set(),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) => is_finite(eval, a) && is_finite(eval, b),
            ComposedSet::Intersection(a, b) => is_finite(eval, a) || is_finite(eval, b),
            ComposedSet::Complement(_) => false,
        },
        Value::Trait(tr) if eval.registry.is_trait_sealed(tr) => eval
            .registry
            .implementing_natures(tr)
            .iter()
            .all(|n| is_finite(eval, &Value::Nature(n.clone()))),
        _ => false,
    }
}

/// Iterator over enumerable sets, ordering `_Orderable` finite/range sources when possible.
pub enum SetIter {
    Vec {
        items: Vec<Value>,
        idx: usize,
    },
    IntRange {
        cur: ChirpInt,
        upper: ChirpInt,
        inclusive: bool,
    },
    IntAscendingFrom {
        cur: ChirpInt,
    },
    IntDescendingFrom {
        cur: ChirpInt,
    },
    CharRange {
        cur: u32,
        upper: u32,
        inclusive: bool,
    },
    AllInts {
        step: i64, // 0, 1, -1, 2, -2, ...
    },
    Filtered {
        inner: Box<SetIter>,
        filter_set: Value,
    },
}

impl SetIter {
    pub fn next_item(
        &mut self,
        eval: &mut Evaluator,
        span: Option<Span>,
    ) -> Result<Option<Value>, Signal> {
        match self {
            SetIter::Vec { items, idx } => {
                if *idx < items.len() {
                    let v = items[*idx].clone();
                    *idx += 1;
                    Ok(Some(v))
                } else {
                    Ok(None)
                }
            }
            SetIter::IntRange {
                cur,
                upper,
                inclusive,
            } => {
                let done = if *inclusive {
                    *cur > *upper
                } else {
                    *cur >= *upper
                };
                if done {
                    Ok(None)
                } else {
                    let v = Value::Int(cur.clone());
                    *cur = cur.add(&ChirpInt::from_i64(1));
                    Ok(Some(v))
                }
            }
            SetIter::IntAscendingFrom { cur } => {
                let v = Value::Int(cur.clone());
                *cur = cur.add(&ChirpInt::from_i64(1));
                Ok(Some(v))
            }
            SetIter::IntDescendingFrom { cur } => {
                let v = Value::Int(cur.clone());
                *cur = cur.sub(&ChirpInt::from_i64(1));
                Ok(Some(v))
            }
            SetIter::CharRange {
                cur,
                upper,
                inclusive,
            } => {
                let done = if *inclusive {
                    *cur > *upper
                } else {
                    *cur >= *upper
                };
                if done {
                    Ok(None)
                } else {
                    let cp = CodePoint(*cur);
                    *cur += 1;
                    Ok(Some(Value::Char(cp)))
                }
            }
            SetIter::AllInts { step } => {
                let val = *step;
                *step = if *step <= 0 { -*step + 1 } else { -*step };
                Ok(Some(Value::Int(ChirpInt::from_i64(val))))
            }
            SetIter::Filtered { inner, filter_set } => {
                while let Some(v) = inner.next_item(eval, span)? {
                    if belongs(eval, &v, filter_set, span)? {
                        return Ok(Some(v));
                    }
                }
                Ok(None)
            }
        }
    }
}

pub fn make_set_iter(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<SetIter, Signal> {
    require_set(eval, source, span)?;
    match source {
        Value::EnumeratedSet(es) => {
            let mut items = es.0.clone();
            sort_if_uniform_orderable(eval, &mut items, span)?;
            Ok(SetIter::Vec { items, idx: 0 })
        }
        Value::Nature(Nature::Bool) => Ok(SetIter::Vec {
            items: vec![Value::Bool(false), Value::Bool(true)],
            idx: 0,
        }),
        Value::TupleShape(ts) if ts.0.is_empty() => Ok(SetIter::Vec {
            items: vec![Value::Seq(Rc::from(Vec::new()))],
            idx: 0,
        }),
        Value::SeqOfSet(sos) if sos.0.is_empty_enumerated_set() => Ok(SetIter::Vec {
            items: vec![Value::Seq(Rc::from(Vec::new()))],
            idx: 0,
        }),
        Value::Nature(Nature::Enum(def)) => {
            let items = def
                .symbols
                .iter()
                .map(|sym| {
                    Value::EnumValue(Rc::new(EnumValue {
                        def: def.clone(),
                        symbol: sym.clone(),
                    }))
                })
                .collect();
            Ok(SetIter::Vec { items, idx: 0 })
        }
        Value::Nature(Nature::Finite(fin)) => {
            let items = (0..fin.count)
                .map(|index| {
                    Value::FiniteValue(Rc::new(FiniteValue {
                        nature: fin.clone(),
                        index,
                    }))
                })
                .collect();
            Ok(SetIter::Vec { items, idx: 0 })
        }
        Value::Nature(Nature::Char) => Ok(SetIter::CharRange {
            cur: 0,
            upper: CodePoint::MAX,
            inclusive: true,
        }),
        Value::Nature(Nature::Int) => Ok(SetIter::AllInts { step: 0 }),
        Value::RangeSet(rs) => match rs.bound_nature() {
            Nature::Int => {
                let one = ChirpInt::from_i64(1);
                match (&rs.lower, &rs.upper) {
                    (Some(lo), Some(hi)) => {
                        let (Value::Int(l), Value::Int(u)) = (&lo.value, &hi.value) else {
                            unreachable!()
                        };
                        let start = if lo.inclusive { l.clone() } else { l.add(&one) };
                        Ok(SetIter::IntRange {
                            cur: start,
                            upper: u.clone(),
                            inclusive: hi.inclusive,
                        })
                    }
                    (Some(lo), None) => {
                        let Value::Int(l) = &lo.value else {
                            unreachable!()
                        };
                        let start = if lo.inclusive { l.clone() } else { l.add(&one) };
                        Ok(SetIter::IntAscendingFrom { cur: start })
                    }
                    (None, Some(hi)) => {
                        let Value::Int(u) = &hi.value else {
                            unreachable!()
                        };
                        let start = if hi.inclusive { u.clone() } else { u.sub(&one) };
                        Ok(SetIter::IntDescendingFrom { cur: start })
                    }
                    (None, None) => unreachable!(),
                }
            }
            Nature::Char => match char_interval(rs) {
                Some((lo, hi)) => Ok(SetIter::CharRange {
                    cur: lo,
                    upper: hi,
                    inclusive: true,
                }),
                None => Ok(SetIter::Vec {
                    items: Vec::new(),
                    idx: 0,
                }),
            },
            other => {
                Err(eval.trap_error(format!("range of nature {other} is not enumerable"), span))
            }
        },
        Value::PredicateSet(ps) => {
            let inner = make_set_iter(eval, ps.domain(), span)?;
            Ok(SetIter::Filtered {
                inner: Box::new(inner),
                filter_set: source.clone(),
            })
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) if is_finite(eval, a) && is_finite(eval, b) => {
                let mut ia = make_set_iter(eval, a, span)?;
                let mut ib = make_set_iter(eval, b, span)?;
                let mut items = Vec::new();
                while let Some(v) = ia.next_item(eval, span)? {
                    items.push(v);
                }
                while let Some(v) = ib.next_item(eval, span)? {
                    if !items.iter().any(|x| same(x, &v)) {
                        items.push(v);
                    }
                }
                sort_if_uniform_orderable(eval, &mut items, span)?;
                Ok(SetIter::Vec { items, idx: 0 })
            }
            ComposedSet::Intersection(a, b) => {
                if is_finite(eval, a) && is_enumerable(eval, a) {
                    let inner = make_set_iter(eval, a, span)?;
                    Ok(SetIter::Filtered {
                        inner: Box::new(inner),
                        filter_set: b.clone(),
                    })
                } else if is_finite(eval, b) && is_enumerable(eval, b) {
                    let inner = make_set_iter(eval, b, span)?;
                    Ok(SetIter::Filtered {
                        inner: Box::new(inner),
                        filter_set: a.clone(),
                    })
                } else {
                    Err(eval.trap_error("set is not enumerable", span))
                }
            }
            _ => Err(eval.trap_error("set is not enumerable", span)),
        },
        _ => Err(eval.trap_error(
            format!("set of nature {} is not enumerable", source.nature()),
            span,
        )),
    }
}

fn sort_if_uniform_orderable(
    eval: &mut Evaluator,
    items: &mut [Value],
    span: Option<Span>,
) -> Result<(), Signal> {
    if items.len() <= 1 {
        return Ok(());
    }
    if items.iter().all(|v| matches!(v, Value::Int(_))) {
        items.sort_by(|a, b| match (a, b) {
            (Value::Int(x), Value::Int(y)) => x.cmp(y),
            _ => Ordering::Equal,
        });
        return Ok(());
    }
    if items.iter().all(|v| matches!(v, Value::Char(_))) {
        items.sort_by(|a, b| match (a, b) {
            (Value::Char(x), Value::Char(y)) => x.cmp(y),
            _ => Ordering::Equal,
        });
        return Ok(());
    }
    let first_nat = items[0].nature();
    if items.iter().all(|v| same_nature(&v.nature(), &first_nat))
        && is_orderable_nature(eval, &first_nat)
    {
        for i in 1..items.len() {
            let mut j = i;
            while j > 0 {
                let ord = orderable_cmp(eval, &items[j - 1], &items[j], span)?;
                if ord == Ordering::Greater {
                    items.swap(j - 1, j);
                    j -= 1;
                } else {
                    break;
                }
            }
        }
    }
    Ok(())
}

#[inline(never)]
fn try_subset_tuple_shape(
    eval: &mut Evaluator,
    ta: &TupleShape,
    b: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    if ta.0.is_empty() {
        let empty = Value::Seq(Rc::from(Vec::new()));
        return Ok(Some(belongs(eval, &empty, b, span)?));
    }
    match b {
        Value::TupleShape(tb) if ta.0.len() == tb.0.len() => {
            for (ca, cb) in ta.0.iter().zip(tb.0.iter()) {
                if try_subset(eval, ca, cb, budget, span)? != Some(true) {
                    return Ok(None);
                }
            }
            Ok(Some(true))
        }
        Value::Nature(Nature::Seq) => Ok(Some(true)),
        Value::SeqOfSet(db) => {
            for ca in &ta.0 {
                if try_subset(eval, ca, &db.0, budget, span)? != Some(true) {
                    return Ok(None);
                }
            }
            Ok(Some(true))
        }
        _ => Ok(None),
    }
}

pub fn try_subset(
    eval: &mut Evaluator,
    a: &Value,
    b: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    // Mandatory floor (independent of `proof_budget`, runs even at budget == 0):
    if same(a, b) {
        return Ok(Some(true));
    }
    if a.is_empty_enumerated_set() || is_universal_value(eval, b) {
        return Ok(Some(true));
    }

    // Two enumerated sets
    if let (Value::EnumeratedSet(sa), Value::EnumeratedSet(sb)) = (a, b) {
        return Ok(Some(sa.0.iter().all(|elem| sb.contains(elem))));
    }

    // Integer bounds and finite entries decide inclusion independently of the proof budget.
    let integer_set = |v: &Value| match v {
        Value::Nature(Nature::Int) => true,
        Value::RangeSet(r) => matches!(r.bound_nature(), Nature::Int),
        Value::EnumeratedSet(e) => e.0.iter().all(|x| matches!(x, Value::Int(_))),
        _ => false,
    };
    if integer_set(a) && integer_set(b) {
        let answer = match (a, b) {
            (_, Value::Nature(Nature::Int)) => true,
            (Value::Nature(Nature::Int), _) => false,
            (Value::EnumeratedSet(e), _) => {
                for elem in &e.0 {
                    if !belongs(eval, elem, b, span)? {
                        return Ok(Some(false));
                    }
                }
                true
            }
            (Value::RangeSet(r), Value::RangeSet(other)) => {
                return range_subset_range(eval, r, other, span);
            }
            (Value::RangeSet(r), Value::EnumeratedSet(e)) => {
                let Some(len) = small_range_len(r, e.0.len()) else {
                    return Ok(Some(false));
                };
                let mut covered = 0;
                for elem in &e.0 {
                    if belongs(eval, elem, a, span)? {
                        covered += 1;
                    }
                }
                covered == len
            }
            _ => unreachable!(),
        };
        return Ok(Some(answer));
    }

    // TupleShape `a` vs TupleShape `b`, `_seq`, or `_seq_of(D)`
    if let Value::TupleShape(ta) = a {
        if let Some(ans) = try_subset_tuple_shape(eval, ta, b, budget.saturating_sub(1), span)? {
            return Ok(Some(ans));
        }
    }

    // `_seq_of(A)` vs `_seq`, `_seq_of(B)`, or `{[]}`/`has []` when `A` is empty
    if let Value::SeqOfSet(sa) = a {
        if matches!(b, Value::Nature(Nature::Seq)) {
            return Ok(Some(true));
        }
        if let Value::SeqOfSet(sb) = b {
            if try_subset(eval, &sa.0, &sb.0, budget.saturating_sub(1), span)? == Some(true) {
                return Ok(Some(true));
            }
        }
        if sa.0.is_empty_enumerated_set() {
            let empty = Value::Seq(Rc::from(Vec::new()));
            return Ok(Some(belongs(eval, &empty, b, span)?));
        }
    }

    // `_seq` vs `_seq_of(D)` whenever `_any ⊆ D`
    if let (Value::Nature(Nature::Seq), Value::SeqOfSet(db)) = (a, b) {
        if try_subset(
            eval,
            &Value::UniversalSet,
            &db.0,
            budget.saturating_sub(1),
            span,
        )? == Some(true)
        {
            return Ok(Some(true));
        }
    }

    // Bool vs EnumeratedSet / Bool
    if matches!(a, Value::Nature(Nature::Bool)) {
        if let Value::EnumeratedSet(sb) = b {
            return Ok(Some(
                sb.contains(&Value::Bool(true)) && sb.contains(&Value::Bool(false)),
            ));
        }
    }
    if budget == 0 {
        return Ok(None);
    }

    // EnumeratedSet `a` (small finite) vs any set `b`
    if let Value::EnumeratedSet(sa) = a {
        if sa.0.len() <= budget {
            for elem in &sa.0 {
                if !belongs(eval, elem, b, span)? {
                    return Ok(Some(false));
                }
            }
            return Ok(Some(true));
        }
    }

    if let (Value::Nature(Nature::Bool), _) = (a, b) {
        let t = belongs(eval, &Value::Bool(true), b, span)?;
        let f = belongs(eval, &Value::Bool(false), b, span)?;
        return Ok(Some(t && f));
    }

    // Small EnumDef / FiniteNature `a`
    if let Value::Nature(Nature::Enum(ed)) = a {
        if ed.symbols.is_empty() {
            return Ok(Some(true));
        }
        if ed.symbols.len() <= budget {
            for sym in &ed.symbols {
                let ev = Value::EnumValue(Rc::new(EnumValue {
                    def: ed.clone(),
                    symbol: sym.clone(),
                }));
                if !belongs(eval, &ev, b, span)? {
                    return Ok(Some(false));
                }
            }
            return Ok(Some(true));
        }
    }
    if let Value::Nature(Nature::Finite(fin)) = a {
        if fin.count == 0 {
            return Ok(Some(true));
        }
        if fin.count <= budget {
            for idx in 0..fin.count {
                let fv = Value::FiniteValue(Rc::new(FiniteValue {
                    nature: fin.clone(),
                    index: idx,
                }));
                if !belongs(eval, &fv, b, span)? {
                    return Ok(Some(false));
                }
            }
            return Ok(Some(true));
        }
    }

    // Nature vs Nature
    if let (Value::Nature(na), Value::Nature(nb)) = (a, b) {
        if same_nature(na, nb) {
            return Ok(Some(true));
        }
        if !is_possibly_empty_nature(na) {
            return Ok(Some(false));
        }
    }

    // Nature vs Trait
    if let (Value::Nature(na), Value::Trait(tr)) = (a, b) {
        if eval.registry.implements(tr, na) {
            return Ok(Some(true));
        }
        if eval.registry.is_pair_absence_permanent(tr, na) && !is_possibly_empty_nature(na) {
            return Ok(Some(false));
        }
    }

    // Nature vs RangeSet
    if let (Value::Nature(na), Value::RangeSet(rb)) = (a, b) {
        if same_nature(na, &rb.bound_nature()) {
            if matches!(na, Nature::Int) {
                return Ok(Some(false));
            }
            if matches!(na, Nature::Char) {
                return Ok(Some(is_full_char_range(rb)));
            }
        } else if !is_possibly_empty_nature(na) {
            return Ok(Some(false));
        }
    }

    // RangeSet vs Nature / RangeSet / small EnumeratedSet
    if let Value::RangeSet(ra) = a {
        if let Value::Nature(nb) = b {
            if same_nature(&ra.bound_nature(), nb) {
                return Ok(Some(true));
            }
            return match try_is_empty_range(eval, ra, span)? {
                Some(true) => Ok(Some(true)),
                Some(false) => Ok(Some(false)),
                None => Ok(None),
            };
        }
        if let Value::RangeSet(rb) = b {
            if try_is_empty_range(eval, ra, span)? == Some(true) {
                return Ok(Some(true));
            }
            if same_nature(&ra.bound_nature(), &rb.bound_nature()) {
                return range_subset_range(eval, ra, rb, span);
            }
            if try_is_empty_range(eval, ra, span)? == Some(false) {
                return Ok(Some(false));
            }
            return Ok(None);
        }
        // Small integer/char range against finite set `b`
        if let Some(len) = small_range_len(ra, budget) {
            let mut it = make_set_iter(eval, a, span)?;
            let mut count = 0;
            while let Some(elem) = it.next_item(eval, span)? {
                count += 1;
                if count > len {
                    break;
                }
                if !belongs(eval, &elem, b, span)? {
                    return Ok(Some(false));
                }
            }
            return Ok(Some(true));
        }
    }

    // Small EnumeratedSet `b` vs infinite non-empty `a`
    if let Value::EnumeratedSet(sb) = b {
        if sb.0.is_empty() && is_known_non_empty(eval, a, span)? {
            return Ok(Some(false));
        }
    }

    // Shape `a` vs Shape `b`
    if let (Value::Shape(sa), Value::Shape(sb)) = (a, b) {
        if shape_subset_shape(eval, sa, sb, budget - 1, span)? == Some(true) {
            return Ok(Some(true));
        }
    }

    // StructDef `a` vs Shape `b`
    if let (Value::Nature(Nature::Struct(def)), Value::Shape(sb)) = (a, b) {
        let shape = def.try_shape().ok_or_else(|| {
            eval.trap_error(
                "cannot inspect unresolved recursive struct-definition during Phase 1",
                span,
            )
        })?;
        if shape_subset_shape(eval, &shape, sb, budget - 1, span)? == Some(true) {
            return Ok(Some(true));
        }
    }

    // RecursiveSet unwrapping (with cycle detection and inconclusive-pair memoization)
    if matches!(a, Value::RecursiveSet(_)) || matches!(b, Value::RecursiveSet(_)) {
        if eval
            .active_subset
            .iter()
            .any(|(sa, sb)| same(sa, a) && same(sb, b))
        {
            return Ok(None);
        }
        if eval
            .failed_subset
            .iter()
            .any(|(sa, sb, prev_budget)| *prev_budget >= budget && same(sa, a) && same(sb, b))
        {
            return Ok(None);
        }
        let is_outermost = eval.active_subset.is_empty();
        eval.active_subset.push((a.clone(), b.clone()));
        let unwrap_res = (|| -> Result<Option<bool>, Signal> {
            if let Value::RecursiveSet(rs) = a {
                let target = rs.try_target().ok_or_else(|| {
                    eval.trap_error(
                        "cannot inspect unresolved recursive set during Phase 1",
                        span,
                    )
                })?;
                if let Some(ans) = try_subset(eval, &target, b, budget - 1, span)? {
                    return Ok(Some(ans));
                }
            }
            if let Value::RecursiveSet(rs) = b {
                let target = rs.try_target().ok_or_else(|| {
                    eval.trap_error(
                        "cannot inspect unresolved recursive set during Phase 1",
                        span,
                    )
                })?;
                if let Some(ans) = try_subset(eval, a, &target, budget - 1, span)? {
                    return Ok(Some(ans));
                }
            }
            Ok(None)
        })();
        eval.active_subset.pop();
        if is_outermost {
            eval.failed_subset.clear();
        }
        match unwrap_res {
            Ok(Some(ans)) => return Ok(Some(ans)),
            Ok(None) => {
                if !is_outermost {
                    eval.failed_subset.push((a.clone(), b.clone(), budget));
                }
            }
            Err(e) => return Err(e),
        }
    }

    // PredicateSet `{ x: D | P }` vs `D`
    if let Value::PredicateSet(ps) = a {
        if try_subset(eval, ps.domain(), b, budget - 1, span)? == Some(true) {
            return Ok(Some(true));
        }
    }

    // DerefSet `@A` vs `_Dereferenceable` / `@B`
    if let Value::DerefSet(da) = a {
        if let Value::Trait(tr) = b {
            if let Some(deref_trait) = &eval.registry.dereferenceable_trait {
                if crate::model::same::same_computation(&tr.factory, &deref_trait.factory) {
                    return Ok(Some(true));
                }
            }
        }
        if let Value::DerefSet(db) = b {
            if try_subset(eval, &da.0, &db.0, budget - 1, span)? == Some(true) {
                return Ok(Some(true));
            }
        }
    }

    // Composed sets algebraic structural rules
    if let Value::ComposedSet(ca) = a {
        match ca.as_ref() {
            ComposedSet::Union(x, y) => {
                if try_subset(eval, x, b, budget - 1, span)? == Some(true)
                    && try_subset(eval, y, b, budget - 1, span)? == Some(true)
                {
                    return Ok(Some(true));
                }
            }
            ComposedSet::Intersection(x, y) => {
                if try_subset(eval, x, b, budget - 1, span)? == Some(true)
                    || try_subset(eval, y, b, budget - 1, span)? == Some(true)
                {
                    return Ok(Some(true));
                }
                if let Some(collapsed) = try_collapse_to_range(eval, a, span)? {
                    let collapsed_val = Value::RangeSet(Rc::new(collapsed));
                    if let Some(ans) = try_subset(eval, &collapsed_val, b, budget - 1, span)? {
                        return Ok(Some(ans));
                    }
                }
                let can_filter_x = small_finite_enumerable_len(eval, x, budget).is_some()
                    && is_set_belongs_terminating(eval, y);
                let can_filter_y = small_finite_enumerable_len(eval, y, budget).is_some()
                    && is_set_belongs_terminating(eval, x);
                if can_filter_x || can_filter_y {
                    let mut it = make_set_iter(eval, a, span)?;
                    let mut steps = 0;
                    let mut ok = true;
                    while let Some(elem) = it.next_item(eval, span)? {
                        steps += 1;
                        if steps > budget {
                            ok = false;
                            break;
                        }
                        if !belongs(eval, &elem, b, span)? {
                            return Ok(Some(false));
                        }
                    }
                    if ok {
                        return Ok(Some(true));
                    }
                }
            }
            ComposedSet::Complement(_) => {}
        }
    }
    if let Value::ComposedSet(cb) = b {
        match cb.as_ref() {
            ComposedSet::Union(x, y) => {
                if try_subset(eval, a, x, budget - 1, span)? == Some(true)
                    || try_subset(eval, a, y, budget - 1, span)? == Some(true)
                {
                    return Ok(Some(true));
                }
            }
            ComposedSet::Intersection(x, y) => {
                if try_subset(eval, a, x, budget - 1, span)? == Some(true)
                    && try_subset(eval, a, y, budget - 1, span)? == Some(true)
                {
                    return Ok(Some(true));
                }
            }
            ComposedSet::Complement(s) => {
                // `a ⊆ ~s` if `belongs_range(s, a) == AlwaysFalse` and `belongs` terminates
                if belongs_range(eval, s, a, budget - 1, span)? == BelongsRange::AlwaysFalse {
                    return Ok(Some(true));
                }
            }
        }
    }

    // Fallback via `belongs_range(b, a)` when `b` is built-in or terminating `_Set`
    if budget > 1 {
        let br = belongs_range(eval, b, a, budget - 1, span)?;
        if br == BelongsRange::AlwaysTrue && is_set_belongs_terminating(eval, b) {
            return Ok(Some(true));
        }
    }

    Ok(None)
}

fn small_finite_enumerable_len(eval: &Evaluator, set: &Value, max: usize) -> Option<usize> {
    match set {
        Value::EnumeratedSet(es) => (es.0.len() <= max).then_some(es.0.len()),
        Value::Nature(Nature::Bool) => (2 <= max).then_some(2),
        Value::Nature(Nature::Enum(ed)) => (ed.symbols.len() <= max).then_some(ed.symbols.len()),
        Value::Nature(Nature::Finite(fin)) => (fin.count <= max).then_some(fin.count),
        Value::RangeSet(rs) => small_range_len(rs, max),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) => {
                let la = small_finite_enumerable_len(eval, a, max)?;
                let lb = small_finite_enumerable_len(eval, b, max)?;
                la.checked_add(lb).filter(|&n| n <= max)
            }
            ComposedSet::Intersection(a, b) => small_finite_enumerable_len(eval, a, max)
                .filter(|_| is_set_belongs_terminating(eval, b))
                .or_else(|| {
                    small_finite_enumerable_len(eval, b, max)
                        .filter(|_| is_set_belongs_terminating(eval, a))
                }),
            ComposedSet::Complement(_) => None,
        },
        _ => None,
    }
}

pub(super) fn is_set_belongs_terminating(eval: &Evaluator, set: &Value) -> bool {
    if is_universal_value(eval, set) {
        return true;
    }
    if matches!(
        set,
        Value::Nature(_) | Value::Trait(_) | Value::EnumeratedSet(_) | Value::LabelSet(_)
    ) {
        return true;
    }
    if let Value::ComposedSet(cs) = set {
        return match cs.as_ref() {
            ComposedSet::Union(a, b) | ComposedSet::Intersection(a, b) => {
                is_set_belongs_terminating(eval, a) && is_set_belongs_terminating(eval, b)
            }
            ComposedSet::Complement(inner) => is_set_belongs_terminating(eval, inner),
        };
    }
    if let Value::RangeSet(rs) = set {
        let nat = rs.bound_nature();
        if matches!(nat, Nature::Int | Nature::Char) {
            return true;
        }
        if let Some(ord_trait) = &eval.registry.orderable_trait {
            if let Some(impl_sv) = eval.registry.get_implementation(ord_trait, &nat) {
                if let Some(le_fn) = impl_sv.members.get("le") {
                    return analysis::is_terminating(eval, le_fn);
                }
            }
        }
        return false;
    }
    if let Value::DerefSet(ds) = set {
        if let Some(deref_trait) = &eval.registry.dereferenceable_trait {
            if eval.registry.is_trait_sealed(deref_trait) && is_set_belongs_terminating(eval, &ds.0)
            {
                return eval
                    .registry
                    .implementing_natures(deref_trait)
                    .iter()
                    .all(|nat| {
                        eval.registry
                            .get_implementation(deref_trait, nat)
                            .is_some_and(|sv| {
                                sv.members
                                    .get("can_deref")
                                    .is_some_and(|f| analysis::is_terminating(eval, f))
                                    && sv
                                        .members
                                        .get("deref")
                                        .is_some_and(|f| analysis::is_terminating(eval, f))
                            })
                    });
            }
        }
        return false;
    }
    if let Some(set_trait) = &eval.registry.set_trait {
        if let Some(impl_sv) = eval.registry.get_implementation(set_trait, &set.nature()) {
            if let Some(b_fn) = impl_sv.members.get("belongs") {
                return analysis::is_terminating(eval, b_fn);
            }
        }
    }
    false
}

fn shape_subset_shape(
    eval: &mut Evaluator,
    sa: &Shape,
    sb: &Shape,
    budget: usize,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    if budget == 0 {
        return Ok(None);
    }
    // Every field in `sb` must exist in `sa` with `sa[k] ⊆ sb[k]`.
    for (k, b_constraint) in &sb.fields {
        let Some(a_constraint) = sa.fields.get(k) else {
            return Ok(None);
        };
        if try_subset(eval, a_constraint, b_constraint, budget - 1, span)? != Some(true) {
            return Ok(None);
        }
    }
    // If `sb` has a whole-record predicate, require identical predicate when `sa` has one.
    match &sb.predicate {
        None => Ok(Some(true)),
        Some(pb) => match &sa.predicate {
            Some(pa) if crate::model::same::same_computation(pa, pb) => Ok(Some(true)),
            _ => Ok(None),
        },
    }
}

fn is_possibly_empty_nature(n: &Nature) -> bool {
    match n {
        Nature::Enum(ed) => ed.symbols.is_empty(),
        Nature::Finite(fin) => fin.count == 0,
        Nature::Struct(_) => true, // invariant could be unsatisfiable
        _ => false,
    }
}

fn is_known_non_empty(eval: &mut Evaluator, s: &Value, span: Option<Span>) -> Result<bool, Signal> {
    match s {
        Value::EnumeratedSet(es) => Ok(!es.0.is_empty()),
        Value::Nature(n) => Ok(!is_possibly_empty_nature(n)),
        Value::RangeSet(rs) => Ok(try_is_empty_range(eval, rs, span)? == Some(false)),
        Value::UniversalSet => Ok(true),
        _ => Ok(false),
    }
}

fn char_interval(rs: &RangeSet) -> Option<(u32, u32)> {
    if !matches!(rs.bound_nature(), Nature::Char) {
        return None;
    }
    let lo = match &rs.lower {
        None => 0,
        Some(b) => {
            let Value::Char(c) = &b.value else {
                return None;
            };
            if b.inclusive {
                c.0
            } else if c.0 >= CodePoint::MAX {
                return None;
            } else {
                c.0 + 1
            }
        }
    };
    let hi = match &rs.upper {
        None => CodePoint::MAX,
        Some(b) => {
            let Value::Char(c) = &b.value else {
                return None;
            };
            if b.inclusive {
                c.0
            } else if c.0 == 0 {
                return None;
            } else {
                c.0 - 1
            }
        }
    };
    (lo <= hi).then_some((lo, hi))
}

fn is_full_char_range(rs: &RangeSet) -> bool {
    char_interval(rs) == Some((0, CodePoint::MAX))
}

fn int_normalized_bounds(rs: &RangeSet) -> Option<(Option<ChirpInt>, Option<ChirpInt>)> {
    if !matches!(rs.bound_nature(), Nature::Int) {
        return None;
    }
    let one = ChirpInt::from_i64(1);
    let lo = rs.lower.as_ref().map(|b| {
        let Value::Int(i) = &b.value else {
            unreachable!()
        };
        if b.inclusive {
            i.clone()
        } else {
            i.add(&one)
        }
    });
    let hi = rs.upper.as_ref().map(|b| {
        let Value::Int(i) = &b.value else {
            unreachable!()
        };
        if b.inclusive {
            i.clone()
        } else {
            i.sub(&one)
        }
    });
    Some((lo, hi))
}

/// Checks whether `rs` is provably empty (`Some(true)`), provably non-empty (`Some(false)`),
/// or undecided (`None`, e.g. exclusive one-sided range on an opaque custom `_Orderable` nature).
fn try_is_empty_range(
    eval: &mut Evaluator,
    rs: &RangeSet,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    match rs.bound_nature() {
        Nature::Int => {
            let (lo, hi) = int_normalized_bounds(rs).unwrap();
            if let (Some(l), Some(u)) = (lo, hi) {
                Ok(Some(l > u))
            } else {
                Ok(Some(false))
            }
        }
        Nature::Char => Ok(Some(char_interval(rs).is_none())),
        _ => match (&rs.lower, &rs.upper) {
            (Some(lo), Some(hi)) => {
                let cmp = orderable_cmp(eval, &lo.value, &hi.value, span)?;
                let empty = if lo.inclusive && hi.inclusive {
                    cmp == Ordering::Greater
                } else {
                    cmp != Ordering::Less
                };
                if empty {
                    Ok(Some(true))
                } else if lo.inclusive || hi.inclusive {
                    Ok(Some(false))
                } else {
                    Ok(None)
                }
            }
            (Some(lo), None) => {
                if lo.inclusive {
                    Ok(Some(false))
                } else {
                    Ok(None)
                }
            }
            (None, Some(hi)) => {
                if hi.inclusive {
                    Ok(Some(false))
                } else {
                    Ok(None)
                }
            }
            (None, None) => unreachable!(),
        },
    }
}

fn range_subset_range(
    eval: &mut Evaluator,
    a: &RangeSet,
    b: &RangeSet,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    let a_empty = try_is_empty_range(eval, a, span)?;
    if a_empty == Some(true) {
        return Ok(Some(true));
    }

    match a.bound_nature() {
        Nature::Int => {
            let (lo_a, hi_a) = int_normalized_bounds(a).unwrap();
            let (lo_b, hi_b) = int_normalized_bounds(b).unwrap();
            if let (Some(lb), Some(ub)) = (&lo_b, &hi_b) {
                if lb > ub {
                    return Ok(Some(false));
                }
            }
            let lower_ok = match (&lo_a, &lo_b) {
                (_, None) => true,
                (None, Some(_)) => false,
                (Some(la), Some(lb)) => lb <= la,
            };
            let upper_ok = match (&hi_a, &hi_b) {
                (_, None) => true,
                (None, Some(_)) => false,
                (Some(ua), Some(ub)) => ua <= ub,
            };
            Ok(Some(lower_ok && upper_ok))
        }
        Nature::Char => match (char_interval(a), char_interval(b)) {
            (None, _) => Ok(Some(true)),
            (Some(_), None) => Ok(Some(false)),
            (Some((la, ua)), Some((lb, ub))) => Ok(Some(lb <= la && ua <= ub)),
        },
        _ => {
            let lower_implies = match (&a.lower, &b.lower) {
                (_, None) => true,
                (None, Some(_)) => false,
                (Some(alo), Some(blo)) => {
                    let cmp = orderable_cmp(eval, &blo.value, &alo.value, span)?;
                    match (alo.inclusive, blo.inclusive) {
                        (true, false) => cmp == Ordering::Less,
                        _ => cmp != Ordering::Greater,
                    }
                }
            };
            let upper_implies = match (&a.upper, &b.upper) {
                (_, None) => true,
                (None, Some(_)) => false,
                (Some(ahi), Some(bhi)) => {
                    let cmp = orderable_cmp(eval, &ahi.value, &bhi.value, span)?;
                    match (ahi.inclusive, bhi.inclusive) {
                        (true, false) => cmp == Ordering::Less,
                        _ => cmp != Ordering::Greater,
                    }
                }
            };
            if lower_implies && upper_implies {
                return Ok(Some(true));
            }
            if a_empty == Some(false) {
                if try_is_empty_range(eval, b, span)? == Some(true) {
                    return Ok(Some(false));
                }
                if let Some(alo) = &a.lower {
                    if alo.inclusive && !belongs_range_set(eval, &alo.value, b, span)? {
                        return Ok(Some(false));
                    }
                }
                if let Some(ahi) = &a.upper {
                    if ahi.inclusive && !belongs_range_set(eval, &ahi.value, b, span)? {
                        return Ok(Some(false));
                    }
                }
            }
            Ok(None)
        }
    }
}

fn ranges_disjoint(
    eval: &mut Evaluator,
    a: &RangeSet,
    b: &RangeSet,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    if try_is_empty_range(eval, a, span)? == Some(true)
        || try_is_empty_range(eval, b, span)? == Some(true)
    {
        return Ok(Some(true));
    }
    match a.bound_nature() {
        Nature::Int => {
            let (lo_a, hi_a) = int_normalized_bounds(a).unwrap();
            let (lo_b, hi_b) = int_normalized_bounds(b).unwrap();
            let disj = matches!((&hi_a, &lo_b), (Some(ua), Some(lb)) if ua < lb)
                || matches!((&hi_b, &lo_a), (Some(ub), Some(la)) if ub < la);
            Ok(Some(disj))
        }
        Nature::Char => match (char_interval(a), char_interval(b)) {
            (Some((la, ua)), Some((lb, ub))) => Ok(Some(ua < lb || ub < la)),
            _ => Ok(Some(true)),
        },
        _ => {
            if let (Some(ahi), Some(blo)) = (&a.upper, &b.lower) {
                let cmp = orderable_cmp(eval, &ahi.value, &blo.value, span)?;
                if cmp == Ordering::Less
                    || (cmp == Ordering::Equal && !(ahi.inclusive && blo.inclusive))
                {
                    return Ok(Some(true));
                }
            }
            if let (Some(bhi), Some(alo)) = (&b.upper, &a.lower) {
                let cmp = orderable_cmp(eval, &bhi.value, &alo.value, span)?;
                if cmp == Ordering::Less
                    || (cmp == Ordering::Equal && !(bhi.inclusive && alo.inclusive))
                {
                    return Ok(Some(true));
                }
            }
            Ok(None)
        }
    }
}

/// Attempts to algebraically reduce a set (such as `(>=lo) ∩ (<hi)` or `int \ (<3)`) to an
/// equivalent [`RangeSet`] for subset and `belongs_range` reasoning.
fn try_collapse_to_range(
    eval: &mut Evaluator,
    v: &Value,
    span: Option<Span>,
) -> Result<Option<RangeSet>, Signal> {
    match v {
        Value::RangeSet(rs) => Ok(Some((**rs).clone())),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(x, y) => {
                // Case 1: `Nature(N) ∩ ~RangeSet(one_sided on N)` (e.g. `int \ (<3)` == `>=3`)
                if let Some(rs) = collapse_nature_minus_one_sided(x, y)
                    .or_else(|| collapse_nature_minus_one_sided(y, x))
                {
                    if is_set_belongs_terminating(eval, &Value::RangeSet(Rc::new(rs.clone()))) {
                        return Ok(Some(rs));
                    }
                }
                // Case 2: intersection of two ranges (recursively) of the same nature
                if let (Some(rx), Some(ry)) = (
                    try_collapse_to_range(eval, x, span)?,
                    try_collapse_to_range(eval, y, span)?,
                ) {
                    return intersect_two_ranges(eval, &rx, &ry, span);
                }
                // Case 3: `RangeSet(r) ∩ ~RangeSet(one_sided)` on the same nature
                if let (Some(rx), Value::ComposedSet(cy)) =
                    (try_collapse_to_range(eval, x, span)?, y)
                {
                    if let ComposedSet::Complement(Value::RangeSet(ry_neg)) = cy.as_ref() {
                        if let Some(ry) = complement_one_sided_within_nature(ry_neg) {
                            if is_set_belongs_terminating(eval, y) {
                                return intersect_two_ranges(eval, &rx, &ry, span);
                            }
                        }
                    }
                }
                if let (Value::ComposedSet(cx), Some(ry)) =
                    (x, try_collapse_to_range(eval, y, span)?)
                {
                    if let ComposedSet::Complement(Value::RangeSet(rx_neg)) = cx.as_ref() {
                        if let Some(rx) = complement_one_sided_within_nature(rx_neg) {
                            if is_set_belongs_terminating(eval, x) {
                                return intersect_two_ranges(eval, &rx, &ry, span);
                            }
                        }
                    }
                }
                Ok(None)
            }
            _ => Ok(None),
        },
        _ => Ok(None),
    }
}

fn complement_one_sided_within_nature(rs: &RangeSet) -> Option<RangeSet> {
    match (&rs.lower, &rs.upper) {
        (None, Some(hi)) => Some(RangeSet::above(hi.value.clone(), !hi.inclusive)),
        (Some(lo), None) => Some(RangeSet::below(lo.value.clone(), !lo.inclusive)),
        _ => None,
    }
}

fn collapse_nature_minus_one_sided(nat_side: &Value, comp_side: &Value) -> Option<RangeSet> {
    let Value::Nature(n) = nat_side else {
        return None;
    };
    let Value::ComposedSet(cs) = comp_side else {
        return None;
    };
    let ComposedSet::Complement(Value::RangeSet(rs)) = cs.as_ref() else {
        return None;
    };
    if !same_nature(n, &rs.bound_nature()) {
        return None;
    }
    complement_one_sided_within_nature(rs)
}

fn intersect_two_ranges(
    eval: &mut Evaluator,
    a: &RangeSet,
    b: &RangeSet,
    span: Option<Span>,
) -> Result<Option<RangeSet>, Signal> {
    if !same_nature(&a.bound_nature(), &b.bound_nature()) {
        return Ok(None);
    }
    let lower = match (&a.lower, &b.lower) {
        (None, None) => None,
        (Some(l), None) | (None, Some(l)) => Some(l.clone()),
        (Some(la), Some(lb)) => {
            let cmp = orderable_cmp(eval, &la.value, &lb.value, span)?;
            let pick = match cmp {
                Ordering::Greater => la.clone(),
                Ordering::Less => lb.clone(),
                Ordering::Equal => RangeBound {
                    value: la.value.clone(),
                    inclusive: la.inclusive && lb.inclusive,
                },
            };
            Some(pick)
        }
    };
    let upper = match (&a.upper, &b.upper) {
        (None, None) => None,
        (Some(u), None) | (None, Some(u)) => Some(u.clone()),
        (Some(ua), Some(ub)) => {
            let cmp = orderable_cmp(eval, &ua.value, &ub.value, span)?;
            let pick = match cmp {
                Ordering::Less => ua.clone(),
                Ordering::Greater => ub.clone(),
                Ordering::Equal => RangeBound {
                    value: ua.value.clone(),
                    inclusive: ua.inclusive && ub.inclusive,
                },
            };
            Some(pick)
        }
    };
    Ok(Some(RangeSet { lower, upper }))
}

fn small_range_len(rs: &RangeSet, max: usize) -> Option<usize> {
    match rs.bound_nature() {
        Nature::Int => {
            let (Some(l), Some(u)) = int_normalized_bounds(rs)? else {
                return None;
            };
            let len = u.sub(&l).add(&ChirpInt::from_i64(1));
            if len <= ChirpInt::from_i64(0) {
                Some(0)
            } else {
                len.to_usize_checked().filter(|&n| n <= max)
            }
        }
        Nature::Char => match char_interval(rs) {
            None => Some(0),
            Some((l, u)) => {
                let len = (u - l) as usize + 1;
                (len <= max).then_some(len)
            }
        },
        _ => None,
    }
}

/// Checks if `c` is a sound subset of `{true, false}` (for boolean expressions like `if`/`while`).
pub fn check_is_bool(eval: &mut Evaluator, v: &Value, span: Option<Span>) -> Result<bool, Signal> {
    match v {
        Value::Bool(b) => Ok(*b),
        other => Err(eval.trap_error(
            format!(
                "expected boolean (`true` or `false`), got {}",
                other.nature()
            ),
            span,
        )),
    }
}

/// Helper for tests / diagnostics to display a set of natures cleanly.
#[allow(dead_code)]
pub fn collect_enum_names(syms: &BTreeSet<String>) -> String {
    syms.iter().cloned().collect::<Vec<_>>().join(", ")
}

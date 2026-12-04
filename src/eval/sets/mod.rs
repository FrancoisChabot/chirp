mod algebra;
mod belongs_range;
mod ranges;
mod subset;

pub(crate) use algebra::{
    constraint_depends_on_open_trait, extract_int_bounds, int_binary_arith_range, int_neg_range,
    intersect_constraints, native_result_space, union_ranges, IntBounds,
};
pub use belongs_range::{belongs_range, verify_belongs_range_obligation};
pub(in crate::eval) use ranges::char_interval;
use ranges::{
    is_full_char_range, range_subset_range, ranges_disjoint, small_range_len,
    try_collapse_to_range, try_is_empty_range,
};
pub(crate) use subset::is_set_belongs_terminating;
pub(in crate::eval) use subset::sort_if_uniform_orderable;
pub use subset::try_subset;

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::stability::StabilityMode;
use crate::eval::{call, enumeration, Completion, Evaluator, Signal};
use crate::ir::{query, signatures};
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
        Value::Signature(sig) => signatures::check_signature_belongs(eval, candidate, sig, span),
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
    if !enumeration::live(eval, candidate, span)? {
        return Ok(false);
    }
    let target = enumeration::read(eval, candidate, span)?;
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
pub fn validate_shape(
    eval: &mut Evaluator,
    candidate: &Value,
    sh: &Shape,
    span: Option<Span>,
) -> Result<bool, Signal> {
    if eval.belongs_depth > eval.config.max_call_depth {
        return Err(eval.trap_error(
            "maximum belonging evaluation depth exceeded (possible non-terminating predicate set)",
            span,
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
            eval.pure_eval_depth += 1;
            let res = call::invoke_computation_raw(eval, pred, rec, span);
            eval.pure_eval_depth -= 1;
            let res = res?;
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
        Value::TupleShape(_) | Value::SeqOfSet(_) => {
            Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                Value::Nature(Nature::Seq),
            ]))))
        }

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

use std::rc::Rc;

use crate::eval::Evaluator;
use crate::model::{
    same, ChirpInt, ComposedSet, Computation, EnumeratedSet, MutualGroup, NativeId, Nature,
    RangeKind, RangeSet, RecursiveSet, ResultConstraint, Value,
};
use crate::syntax::ast::BinaryOp;

#[derive(Clone, Debug)]
pub(crate) enum IntBounds {
    Empty,
    Interval {
        lo: Option<ChirpInt>,
        hi: Option<ChirpInt>,
    },
    NotInt,
}

pub(crate) fn extract_int_bounds(set: &Value) -> IntBounds {
    match set {
        Value::Nature(Nature::Int) => IntBounds::Interval { lo: None, hi: None },
        Value::EnumeratedSet(es) => {
            if es.0.is_empty() {
                return IntBounds::Empty;
            }
            let mut min_v: Option<ChirpInt> = None;
            let mut max_v: Option<ChirpInt> = None;
            for item in &es.0 {
                let Value::Int(i) = item else {
                    return IntBounds::NotInt;
                };
                min_v = Some(match min_v {
                    None => i.clone(),
                    Some(m) => m.min(i.clone()),
                });
                max_v = Some(match max_v {
                    None => i.clone(),
                    Some(m) => m.max(i.clone()),
                });
            }
            IntBounds::Interval {
                lo: min_v,
                hi: max_v,
            }
        }

        Value::RangeSet(rs) => {
            if !matches!(rs.bound_nature(), Nature::Int) {
                return IntBounds::NotInt;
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
            if let (Some(l), Some(u)) = (&lo, &hi) {
                if l > u {
                    return IntBounds::Empty;
                }
            }
            IntBounds::Interval { lo, hi }
        }

        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                // Handle `int \ (<b)` / `int ∩ ~(<b)` and general intersections of integer bounds
                let mut ba = extract_int_bounds(a);
                let mut bb = extract_int_bounds(b);
                if matches!(bb, IntBounds::NotInt) {
                    if let Some(rs) = as_complement_range(b) {
                        if matches!(rs.bound_nature(), Nature::Int)
                            && !matches!(ba, IntBounds::NotInt)
                        {
                            bb = complement_int_range_bounds(rs);
                        }
                    }
                }
                if matches!(ba, IntBounds::NotInt) {
                    if let Some(rs) = as_complement_range(a) {
                        if matches!(rs.bound_nature(), Nature::Int)
                            && !matches!(bb, IntBounds::NotInt)
                        {
                            ba = complement_int_range_bounds(rs);
                        }
                    }
                }
                intersect_int_bounds(ba, bb)
            }

            _ => IntBounds::NotInt,
        },
        _ => IntBounds::NotInt,
    }
}

fn as_complement_range(v: &Value) -> Option<&RangeSet> {
    let Value::ComposedSet(cs) = v else {
        return None;
    };
    let ComposedSet::Complement(Value::RangeSet(rs)) = cs.as_ref() else {
        return None;
    };
    Some(rs)
}

fn complement_int_range_bounds(rs: &RangeSet) -> IntBounds {
    let one = ChirpInt::from_i64(1);
    match (&rs.lower, &rs.upper) {
        (None, Some(hi)) => {
            let Value::Int(u) = &hi.value else {
                return IntBounds::NotInt;
            };
            let lo = if hi.inclusive { u.add(&one) } else { u.clone() };
            IntBounds::Interval {
                lo: Some(lo),
                hi: None,
            }
        }

        (Some(lo), None) => {
            let Value::Int(l) = &lo.value else {
                return IntBounds::NotInt;
            };
            let hi = if lo.inclusive { l.sub(&one) } else { l.clone() };
            IntBounds::Interval {
                lo: None,
                hi: Some(hi),
            }
        }

        _ => IntBounds::Interval { lo: None, hi: None },
    }
}

pub(crate) fn intersect_int_bounds(a: IntBounds, b: IntBounds) -> IntBounds {
    match (a, b) {
        (IntBounds::Empty, _) | (_, IntBounds::Empty) => IntBounds::Empty,
        (IntBounds::Interval { lo: l1, hi: u1 }, IntBounds::Interval { lo: l2, hi: u2 }) => {
            let lo = match (l1, l2) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            let hi = match (u1, u2) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            if let (Some(l), Some(u)) = (&lo, &hi) {
                if l > u {
                    return IntBounds::Empty;
                }
            }
            IntBounds::Interval { lo, hi }
        }

        _ => IntBounds::NotInt,
    }
}

pub(crate) fn bounds_to_int_set(lo: Option<ChirpInt>, hi: Option<ChirpInt>) -> Value {
    match (lo, hi) {
        (Some(l), Some(u)) => {
            if l > u {
                Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
            } else if l == u {
                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Int(l)])))
            } else {
                Value::RangeSet(Rc::new(RangeSet::two_bounded(
                    Value::Int(l),
                    Value::Int(u),
                    RangeKind::Closed,
                )))
            }
        }

        (Some(l), None) => Value::RangeSet(Rc::new(RangeSet::above(Value::Int(l), true))),
        (None, Some(u)) => Value::RangeSet(Rc::new(RangeSet::below(Value::Int(u), true))),
        (None, None) => Value::Nature(Nature::Int),
    }
}

pub(crate) fn intersect_constraints(a: Value, b: Value) -> Value {
    if same(&a, &b) {
        return a;
    }
    if a.is_empty_enumerated_set() || b.is_empty_enumerated_set() {
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
    }
    if let Value::ComposedSet(cs) = &b {
        if let ComposedSet::Complement(Value::Nature(excl_nat)) = cs.as_ref() {
            if let Value::EnumeratedSet(items) = &a {
                let kept: Vec<Value> = items
                    .0
                    .iter()
                    .filter(|v| !crate::model::same_nature(&v.nature(), excl_nat))
                    .cloned()
                    .collect();
                return Value::EnumeratedSet(Rc::new(EnumeratedSet(kept)));
            }
        }
        if let ComposedSet::Complement(Value::EnumeratedSet(excl)) = cs.as_ref() {
            if let Value::EnumeratedSet(items) = &a {
                let kept: Vec<Value> = items
                    .0
                    .iter()
                    .filter(|v| !excl.contains(v))
                    .cloned()
                    .collect();
                return Value::EnumeratedSet(Rc::new(EnumeratedSet(kept)));
            }
            if let IntBounds::Interval {
                lo: mut lo_opt,
                hi: mut hi_opt,
            } = extract_int_bounds(&a)
            {
                if lo_opt.is_some() || hi_opt.is_some() {
                    let one = ChirpInt::from_i64(1);
                    if let Some(mut lo) = lo_opt.take() {
                        while hi_opt.as_ref().is_none_or(|hi| lo <= *hi)
                            && excl.contains(&Value::Int(lo.clone()))
                        {
                            lo = lo.add(&one);
                        }
                        lo_opt = Some(lo);
                    }
                    if let Some(mut hi) = hi_opt.take() {
                        while lo_opt.as_ref().is_none_or(|lo| *lo <= hi)
                            && excl.contains(&Value::Int(hi.clone()))
                        {
                            hi = hi.sub(&one);
                        }
                        hi_opt = Some(hi);
                    }
                    if let (Some(lo), Some(hi)) = (&lo_opt, &hi_opt) {
                        if lo > hi {
                            return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
                        }
                    }
                    let remaining: Vec<Value> = excl
                        .0
                        .iter()
                        .filter(|v| match v {
                            Value::Int(i) => {
                                lo_opt.as_ref().is_none_or(|lo| *i >= *lo)
                                    && hi_opt.as_ref().is_none_or(|hi| *i <= *hi)
                            }
                            _ => false,
                        })
                        .cloned()
                        .collect();
                    let trimmed = bounds_to_int_set(lo_opt, hi_opt);
                    return if remaining.is_empty() {
                        trimmed
                    } else {
                        let rem_comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(
                            Value::EnumeratedSet(Rc::new(EnumeratedSet(remaining))),
                        )));
                        Value::ComposedSet(Rc::new(ComposedSet::Intersection(trimmed, rem_comp)))
                    };
                }
            }
        }
    }
    if let IntBounds::Interval { lo, hi } =
        intersect_int_bounds(extract_int_bounds(&a), extract_int_bounds(&b))
    {
        return bounds_to_int_set(lo, hi);
    } else if matches!(
        intersect_int_bounds(extract_int_bounds(&a), extract_int_bounds(&b)),
        IntBounds::Empty
    ) {
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
    }
    Value::ComposedSet(Rc::new(ComposedSet::Intersection(a, b)))
}

pub(crate) fn union_ranges(a: Value, b: Value) -> Value {
    if a.is_empty_enumerated_set() {
        return b;
    }
    if b.is_empty_enumerated_set() {
        return a;
    }
    if same(&a, &b) {
        return a;
    }
    if let (Value::EnumeratedSet(sa), Value::EnumeratedSet(sb)) = (&a, &b) {
        let mut combined = sa.0.clone();
        combined.extend(sb.0.iter().cloned());
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(combined)));
    }
    Value::ComposedSet(Rc::new(ComposedSet::Union(a, b)))
}

pub(crate) fn constraint_depends_on_open_trait(eval: &Evaluator, v: &Value) -> bool {
    let mut visited_recursive = Vec::new();
    let mut visited_knots = Vec::new();
    constraint_depends_on_open_trait_inner(eval, v, &mut visited_recursive, &mut visited_knots)
}

fn computation_captures_open_trait(
    eval: &Evaluator,
    comp: &Computation,
    visited_recursive: &mut Vec<*const RecursiveSet>,
    visited_knots: &mut Vec<(*const MutualGroup, usize)>,
) -> bool {
    match comp {
        Computation::UserLambda { captures, .. }
        | Computation::PredicateLambda { captures, .. } => captures.iter().any(|(_, v)| {
            constraint_depends_on_open_trait_inner(eval, v, visited_recursive, visited_knots)
        }),
        Computation::Native { captures, .. } => captures.iter().any(|v| {
            constraint_depends_on_open_trait_inner(eval, v, visited_recursive, visited_knots)
        }),
        Computation::RecursiveKnot { group, index, .. } => {
            let Some(g) = group.upgrade() else {
                return false;
            };
            let knot_id = (Rc::as_ptr(&g), *index);
            if visited_knots.contains(&knot_id) {
                return false;
            }
            visited_knots.push(knot_id);
            let res = comp.try_target().is_some_and(|t| {
                computation_captures_open_trait(eval, &t, visited_recursive, visited_knots)
            });
            visited_knots.pop();
            res
        }
        Computation::Ffi(_) => false,
    }
}

fn constraint_depends_on_open_trait_inner(
    eval: &Evaluator,
    v: &Value,
    visited_recursive: &mut Vec<*const RecursiveSet>,
    visited_knots: &mut Vec<(*const MutualGroup, usize)>,
) -> bool {
    match v {
        Value::Trait(t) => !eval.registry.is_trait_sealed(t),
        Value::DerefSet(ds) => {
            constraint_depends_on_open_trait_inner(eval, &ds.0, visited_recursive, visited_knots)
        }
        Value::SeqOfSet(ss) => {
            constraint_depends_on_open_trait_inner(eval, &ss.0, visited_recursive, visited_knots)
        }
        Value::TupleShape(ts) => ts.0.iter().any(|c| {
            constraint_depends_on_open_trait_inner(eval, c, visited_recursive, visited_knots)
        }),
        Value::Shape(sh) => {
            sh.fields.values().any(|c| {
                constraint_depends_on_open_trait_inner(eval, c, visited_recursive, visited_knots)
            }) || sh.predicate.as_ref().is_some_and(|p| {
                computation_captures_open_trait(eval, p, visited_recursive, visited_knots)
            })
        }
        Value::ParamSpace(ps) => {
            ps.shape.fields.values().any(|c| {
                constraint_depends_on_open_trait_inner(eval, c, visited_recursive, visited_knots)
            }) || ps.shape.predicate.as_ref().is_some_and(|p| {
                computation_captures_open_trait(eval, p, visited_recursive, visited_knots)
            })
        }
        Value::PredicateSet(ps) => {
            constraint_depends_on_open_trait_inner(
                eval,
                ps.domain(),
                visited_recursive,
                visited_knots,
            ) || ps.shape.predicate.as_ref().is_some_and(|p| {
                computation_captures_open_trait(eval, p, visited_recursive, visited_knots)
            })
        }
        Value::Signature(sig) => {
            sig.input.fields.values().any(|c| {
                constraint_depends_on_open_trait_inner(eval, c, visited_recursive, visited_knots)
            }) || sig.input.predicate.as_ref().is_some_and(|p| {
                computation_captures_open_trait(eval, p, visited_recursive, visited_knots)
            }) || match &sig.result {
                Some(ResultConstraint::Fixed(r)) => constraint_depends_on_open_trait_inner(
                    eval,
                    r,
                    visited_recursive,
                    visited_knots,
                ),
                Some(ResultConstraint::Dependent(dep)) => computation_captures_open_trait(
                    eval,
                    &dep.computation,
                    visited_recursive,
                    visited_knots,
                ),
                None => false,
            }
        }
        Value::Computation(c) => {
            computation_captures_open_trait(eval, c, visited_recursive, visited_knots)
        }
        Value::Record(r) => r.0.values().any(|val| {
            constraint_depends_on_open_trait_inner(eval, val, visited_recursive, visited_knots)
        }),
        Value::Seq(s) => s.iter().any(|val| {
            constraint_depends_on_open_trait_inner(eval, val, visited_recursive, visited_knots)
        }),
        Value::StructValue(sv) => sv.members.values().any(|val| {
            constraint_depends_on_open_trait_inner(eval, val, visited_recursive, visited_knots)
        }),
        Value::RecursiveSet(rs) => {
            let ptr = Rc::as_ptr(rs);
            if visited_recursive.contains(&ptr) {
                return false;
            }
            visited_recursive.push(ptr);
            let res = rs.try_target().is_some_and(|inner| {
                constraint_depends_on_open_trait_inner(
                    eval,
                    &inner,
                    visited_recursive,
                    visited_knots,
                )
            });
            visited_recursive.pop();
            res
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) | ComposedSet::Intersection(a, b) => {
                constraint_depends_on_open_trait_inner(eval, a, visited_recursive, visited_knots)
                    || constraint_depends_on_open_trait_inner(
                        eval,
                        b,
                        visited_recursive,
                        visited_knots,
                    )
            }
            ComposedSet::Complement(s) => {
                constraint_depends_on_open_trait_inner(eval, s, visited_recursive, visited_knots)
            }
        },
        _ => false,
    }
}

pub(crate) fn int_neg_range(self_c: &Value) -> Value {
    match extract_int_bounds(self_c) {
        IntBounds::Empty => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
        IntBounds::Interval { lo, hi } => {
            bounds_to_int_set(hi.map(|u| u.neg()), lo.map(|l| l.neg()))
        }
        _ => Value::Nature(Nature::Int),
    }
}

pub(crate) fn int_binary_arith_range(op: BinaryOp, self_c: &Value, rhs_c: &Value) -> Value {
    match (extract_int_bounds(self_c), extract_int_bounds(rhs_c)) {
        (IntBounds::Empty, _) | (_, IntBounds::Empty) => {
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        (IntBounds::Interval { lo: l1, hi: u1 }, IntBounds::Interval { lo: l2, hi: u2 }) => {
            match op {
                BinaryOp::Add => {
                    let lo = match (l1, l2) {
                        (Some(a), Some(b)) => Some(a.add(&b)),
                        _ => None,
                    };
                    let hi = match (u1, u2) {
                        (Some(a), Some(b)) => Some(a.add(&b)),
                        _ => None,
                    };
                    bounds_to_int_set(lo, hi)
                }

                BinaryOp::Sub => {
                    let lo = match (l1, u2) {
                        (Some(a), Some(b)) => Some(a.sub(&b)),
                        _ => None,
                    };
                    let hi = match (u1, l2) {
                        (Some(a), Some(b)) => Some(a.sub(&b)),
                        _ => None,
                    };
                    bounds_to_int_set(lo, hi)
                }

                BinaryOp::Mul => match (l1, u1, l2, u2) {
                    (Some(a), Some(b), Some(c), Some(d)) => {
                        let p1 = a.mul(&c);
                        let p2 = a.mul(&d);
                        let p3 = b.mul(&c);
                        let p4 = b.mul(&d);
                        let lo = p1.clone().min(p2.clone()).min(p3.clone()).min(p4.clone());
                        let hi = p1.max(p2).max(p3).max(p4);
                        bounds_to_int_set(Some(lo), Some(hi))
                    }

                    _ => Value::Nature(Nature::Int),
                },
                BinaryOp::Div => match (l1, u1, l2, u2) {
                    (Some(a), Some(b), Some(c), Some(d)) => {
                        let zero = ChirpInt::from_i64(0);
                        if c > zero || d < zero {
                            let q1 = a.div(&c).expect("divisor interval excludes zero");
                            let q2 = a.div(&d).expect("divisor interval excludes zero");
                            let q3 = b.div(&c).expect("divisor interval excludes zero");
                            let q4 = b.div(&d).expect("divisor interval excludes zero");
                            let lo = q1.clone().min(q2.clone()).min(q3.clone()).min(q4.clone());
                            let hi = q1.max(q2).max(q3).max(q4);
                            bounds_to_int_set(Some(lo), Some(hi))
                        } else {
                            Value::Nature(Nature::Int)
                        }
                    }

                    _ => Value::Nature(Nature::Int),
                },
                BinaryOp::Mod => {
                    let zero = ChirpInt::from_i64(0);
                    if let (Some(a), Some(b), Some(c), Some(d)) = (&l1, &u1, &l2, &u2) {
                        if a == b && c == d && !c.is_zero() {
                            let r = a.rem(c).expect("non-zero divisor");
                            return bounds_to_int_set(Some(r.clone()), Some(r));
                        }
                    }
                    if let (Some(c), Some(d)) = (l2, u2) {
                        if c > zero || d < zero {
                            let abs_c = if c < zero { c.neg() } else { c };
                            let abs_d = if d < zero { d.neg() } else { d };
                            let max_abs = abs_c.max(abs_d);
                            let m = max_abs.sub(&ChirpInt::from_i64(1));
                            let (lo, hi) = if l1.as_ref().is_some_and(|a| *a >= zero) {
                                (zero, m)
                            } else if u1.as_ref().is_some_and(|b| *b <= zero) {
                                (m.neg(), zero)
                            } else {
                                (m.neg(), m)
                            };
                            return bounds_to_int_set(Some(lo), Some(hi));
                        }
                    }
                    Value::Nature(Nature::Int)
                }

                _ => Value::Nature(Nature::Int),
            }
        }

        _ => Value::Nature(Nature::Int),
    }
}

pub(crate) fn native_result_space(eval: &Evaluator, id: NativeId) -> Value {
    match id {
        NativeId::ValuesSame
        | NativeId::TraitsImplements
        | NativeId::ComputeIsPure
        | NativeId::ComputeIsTerminating
        | NativeId::SetsEnumerable
        | NativeId::SetsFinite
        | NativeId::EnumerationCan
        | NativeId::EnumerationFinite
        | NativeId::CursorCanAdvance
        | NativeId::BuiltinCursorCanDeref
        | NativeId::SetsIsSet
        | NativeId::MathIntLe
        | NativeId::MathCharLe
        | NativeId::MathStringLe
        | NativeId::StrCanIndex
        | NativeId::SeqCanIndex
        | NativeId::TraitCanIndex
        | NativeId::ComputeIsPredicate
        | NativeId::ComputeIsRangeProducer
        | NativeId::RecordsHas
        | NativeId::BuiltinSetBelongs
        | NativeId::IntrinsicCallableInvokePred
        | NativeId::UnicodeIsXidStart
        | NativeId::UnicodeIsXidContinue
        | NativeId::UnicodeIsWhitespace
        | NativeId::UnicodeIsAlphabetic
        | NativeId::UnicodeIsNumeric
        | NativeId::UnicodeIsLowercase
        | NativeId::UnicodeIsUppercase
        | NativeId::UnicodeIsControl => Value::Nature(Nature::Bool),
        NativeId::MathIntAdd
        | NativeId::MathIntSub
        | NativeId::MathIntMul
        | NativeId::MathIntDiv
        | NativeId::MathIntRem
        | NativeId::MathIntNeg => Value::Nature(Nature::Int),
        NativeId::StrLen | NativeId::SeqLen => Value::RangeSet(Rc::new(RangeSet::two_bounded(
            Value::Int(ChirpInt::from_i64(0)),
            Value::Int(
                ChirpInt::from_decimal_str("18446744073709551615")
                    .expect("u64 max is valid decimal"),
            ),
            RangeKind::Closed,
        ))),
        NativeId::SeqOf => Value::Nature(Nature::SeqOfSet),
        NativeId::SeqPush | NativeId::SeqConcat | NativeId::SeqSlice => Value::Nature(Nature::Seq),
        NativeId::ComputeLambdaParamOrder
        | NativeId::NaturesConstructionOrder
        | NativeId::CallableDefaultParamOrder
        | NativeId::RecordsLabels => Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(
            Value::Nature(Nature::LabelSet),
        ))),
        NativeId::EnumerationStart | NativeId::BuiltinCursorNext => {
            Value::Nature(Nature::EnumerationCursor)
        }
        NativeId::StrIndex | NativeId::CharFromCodePoint => Value::Nature(Nature::Char),
        NativeId::CharCodePoint => Value::ComposedSet(Rc::new(ComposedSet::Union(
            Value::RangeSet(Rc::new(RangeSet::two_bounded(
                Value::Int(ChirpInt::from_i64(0)),
                Value::Int(ChirpInt::from_i64(55295)),
                RangeKind::Closed,
            ))),
            Value::RangeSet(Rc::new(RangeSet::two_bounded(
                Value::Int(ChirpInt::from_i64(57344)),
                Value::Int(ChirpInt::from_i64(1_114_111)),
                RangeKind::Closed,
            ))),
        ))),
        NativeId::StrSlice
        | NativeId::StrConcat
        | NativeId::StrFromChars
        | NativeId::StrDisplay
        | NativeId::SysProgramFile
        | NativeId::LabelsName => Value::Nature(Nature::String),
        NativeId::NaturesNatureKind => Value::Nature(Nature::Enum(Nature::kind_enum())),
        NativeId::SetsDescribeRange | NativeId::RecordsWith | NativeId::ShapesFields => {
            Value::Nature(Nature::Record)
        }
        NativeId::BuiltinSetBelongsRange => Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(true)]))),
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(false)]))),
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                Value::Bool(true),
                Value::Bool(false),
            ]))),
        ]))),
        NativeId::OriginsMint => Value::Nature(Nature::Origin),
        NativeId::ShapesMake => Value::Nature(Nature::Shape),
        NativeId::ParamsStripDefaults => Value::Nature(Nature::ParamSpace),
        NativeId::TraitsMake => Value::Nature(Nature::Trait),
        NativeId::NaturesNatureOf
        | NativeId::NaturesMakeStruct
        | NativeId::NaturesMakeEnum
        | NativeId::NaturesResultSpace
        | NativeId::IntrinsicSetInterfaceFactory
        | NativeId::IntrinsicCallableInterfaceFactory => Value::Nature(Nature::Nature),
        NativeId::ComputeMakeSignature
        | NativeId::ComputeMakeProcedureSignature
        | NativeId::ComputeMakeDependentSignature => Value::Nature(Nature::Signature),
        NativeId::NaturesConstructionArgs | NativeId::ComputeLambdaParamSpace => {
            Value::Nature(Nature::Shape)
        }
        NativeId::NaturesConstructionDefaults | NativeId::ComputeLambdaParamDefaults => {
            Value::Nature(Nature::Record)
        }
        NativeId::ComputeLambdaResultSpace => {
            if let Some(st) = &eval.registry.set_trait {
                Value::Trait(st.clone())
            } else {
                Value::UniversalSet
            }
        }
        NativeId::SetsNaturesInSet => Value::UniversalSet,
        NativeId::TraitsInterface => Value::Nature(Nature::Computation),
        NativeId::TraitsInterfaceCurried => Value::Nature(Nature::Nature),
        NativeId::IoInput | NativeId::IoReadStdin => Value::Nature(Nature::String),
        NativeId::SysArgs => Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(Value::Nature(
            Nature::String,
        )))),
        NativeId::SystemRegister
        | NativeId::TraitsImplement
        | NativeId::TraitsSeal
        | NativeId::TraitsExclude
        | NativeId::ComputePromise
        | NativeId::ComputePanic
        | NativeId::SysExit
        | NativeId::IoPrint
        | NativeId::IoWrite
        | NativeId::IoEprint
        | NativeId::IoEwrite
        | NativeId::TestingExpect
        | NativeId::TestingExpectStdout
        | NativeId::TestingExpectStderr
        | NativeId::TestingExpectExit
        | NativeId::TestingExpectTestFailure
        | NativeId::TestingExpectWarning
        | NativeId::TestingInjectStdin
        | NativeId::TestingReplaceArgs => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
        _ => Value::UniversalSet,
    }
}

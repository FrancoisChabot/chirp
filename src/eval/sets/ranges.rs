use super::*;

pub(in crate::eval) fn char_interval(rs: &RangeSet) -> Option<(u32, u32)> {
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

pub(super) fn is_full_char_range(rs: &RangeSet) -> bool {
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
pub(super) fn try_is_empty_range(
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

pub(super) fn range_subset_range(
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

pub(super) fn ranges_disjoint(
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
pub(super) fn try_collapse_to_range(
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

pub(super) fn small_range_len(rs: &RangeSet, max: usize) -> Option<usize> {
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

use super::*;

#[derive(Clone, Debug)]
pub(super) enum IntBounds {
    Empty,
    Interval {
        lo: Option<ChirpInt>,
        hi: Option<ChirpInt>,
    },
    NotInt,
}

pub(super) fn extract_int_bounds(set: &Value) -> IntBounds {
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

fn intersect_int_bounds(a: IntBounds, b: IntBounds) -> IntBounds {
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

pub(super) fn bounds_to_int_set(lo: Option<ChirpInt>, hi: Option<ChirpInt>) -> Value {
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

pub(super) fn refine_var(env: &mut HashMap<String, Value>, var: &str, fact: Value) {
    let Some(prev) = env.get(var).cloned() else {
        return;
    };
    let narrowed = intersect_constraints(prev, fact);
    env.insert(var.to_string(), narrowed);
}

pub(crate) fn intersect_constraints(a: Value, b: Value) -> Value {
    if same(&a, &b) {
        return a;
    }
    if a.is_empty_enumerated_set() || b.is_empty_enumerated_set() {
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
    }
    if let Value::ComposedSet(cs) = &b {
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

fn refine_int_bound(env: &mut HashMap<String, Value>, var: &str, op: BinaryOp, bound: &ChirpInt) {
    let Some(prev) = env.get(var).cloned() else {
        return;
    };
    let prev_bounds = extract_int_bounds(&prev);
    let one = ChirpInt::from_i64(1);
    let fact = match op {
        BinaryOp::Lt => IntBounds::Interval {
            lo: None,
            hi: Some(bound.sub(&one)),
        },
        BinaryOp::Le => IntBounds::Interval {
            lo: None,
            hi: Some(bound.clone()),
        },
        BinaryOp::Gt => IntBounds::Interval {
            lo: Some(bound.add(&one)),
            hi: None,
        },
        BinaryOp::Ge => IntBounds::Interval {
            lo: Some(bound.clone()),
            hi: None,
        },
        _ => return,
    };
    match intersect_int_bounds(prev_bounds, fact) {
        IntBounds::Empty => {
            env.insert(
                var.to_string(),
                Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
            );
        }

        IntBounds::Interval { lo, hi } => {
            env.insert(var.to_string(), bounds_to_int_set(lo, hi));
        }
        IntBounds::NotInt => {}
    }
}

pub(super) fn refine_condition(
    eval: &Evaluator,
    cond: &Expr,
    branch: bool,
    env: &mut HashMap<String, Value>,
) {
    match &cond.kind {
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr: inner,
        } => refine_condition(eval, inner, !branch, env),
        ExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } => {
            if branch {
                // Combine direct integer lower + upper bounds (e.g. `x >= 0 && x <= 255`) even from `int`!
                refine_condition(eval, left, true, env);
                refine_condition(eval, right, true, env);
                refine_conjunction_int_interval(eval, left, right, env);
            }
        }

        ExprKind::Binary {
            op: BinaryOp::Or,
            left,
            right,
        } => {
            if !branch {
                refine_condition(eval, left, false, env);
                refine_condition(eval, right, false, env);
            }
        }

        ExprKind::Binary {
            op: op @ (BinaryOp::In | BinaryOp::NotIn),
            left,
            right,
        } => {
            let effective_in = if *op == BinaryOp::In { branch } else { !branch };
            if let ExprKind::Ident(var) = &left.kind {
                if let Some(set_val) = eval_static_const(eval, right, env) {
                    if sets::is_set(eval, &set_val)
                        && !constraint_depends_on_open_trait(eval, &set_val)
                    {
                        let fact = if effective_in {
                            set_val
                        } else {
                            Value::ComposedSet(Rc::new(ComposedSet::Complement(set_val)))
                        };
                        refine_var(env, var, fact);
                    }
                }
            }
        }

        ExprKind::Binary {
            op: op @ (BinaryOp::Eq | BinaryOp::Ne),
            left,
            right,
        } => {
            let effective_eq = if *op == BinaryOp::Eq { branch } else { !branch };
            if let ExprKind::Ident(var) = &left.kind {
                if let Some(cval) = eval_static_const(eval, right, env) {
                    let single = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![cval])));
                    let fact = if effective_eq {
                        single
                    } else {
                        Value::ComposedSet(Rc::new(ComposedSet::Complement(single)))
                    };
                    refine_var(env, var, fact);
                }
            }
        }

        ExprKind::Binary {
            op: op @ (BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge),
            left,
            right,
        } => {
            if let ExprKind::Ident(var) = &left.kind {
                if let Some(Value::Int(bound)) = eval_static_const(eval, right, env) {
                    let eff_op = if branch {
                        *op
                    } else {
                        match op {
                            BinaryOp::Lt => BinaryOp::Ge,
                            BinaryOp::Le => BinaryOp::Gt,
                            BinaryOp::Gt => BinaryOp::Le,
                            BinaryOp::Ge => BinaryOp::Lt,
                            _ => unreachable!(),
                        }
                    };
                    refine_int_bound(env, var, eff_op, &bound);
                }
            }
        }

        _ => {}
    }
}

fn extract_single_int_cmp(
    eval: &Evaluator,
    expr: &Expr,
    env: &HashMap<String, Value>,
) -> Option<(String, BinaryOp, ChirpInt)> {
    let ExprKind::Binary { op, left, right } = &expr.kind else {
        return None;
    };
    if !matches!(
        op,
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    ) {
        return None;
    }
    let ExprKind::Ident(var) = &left.kind else {
        return None;
    };
    let Some(Value::Int(bound)) = eval_static_const(eval, right, env) else {
        return None;
    };
    Some((var.clone(), *op, bound))
}

fn refine_conjunction_int_interval(
    eval: &Evaluator,
    left: &Expr,
    right: &Expr,
    env: &mut HashMap<String, Value>,
) {
    let (Some((v1, op1, b1)), Some((v2, op2, b2))) = (
        extract_single_int_cmp(eval, left, env),
        extract_single_int_cmp(eval, right, env),
    ) else {
        return;
    };
    if v1 != v2 {
        return;
    }
    let one = ChirpInt::from_i64(1);
    let mut lo: Option<ChirpInt> = None;
    let mut hi: Option<ChirpInt> = None;
    for (op, b) in [(op1, b1), (op2, b2)] {
        match op {
            BinaryOp::Ge => lo = Some(lo.map_or(b.clone(), |cur| cur.max(b))),
            BinaryOp::Gt => {
                let b1 = b.add(&one);
                lo = Some(lo.map_or(b1.clone(), |cur| cur.max(b1)));
            }
            BinaryOp::Le => hi = Some(hi.map_or(b.clone(), |cur| cur.min(b))),
            BinaryOp::Lt => {
                let b1 = b.sub(&one);
                hi = Some(hi.map_or(b1.clone(), |cur| cur.min(b1)));
            }
            _ => {}
        }
    }
    if let (Some(l), Some(u)) = (lo, hi) {
        let range = if l > u {
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        } else {
            Value::RangeSet(Rc::new(RangeSet::two_bounded(
                Value::Int(l),
                Value::Int(u),
                RangeKind::Closed,
            )))
        };
        refine_var(env, &v1, range);
    }
}

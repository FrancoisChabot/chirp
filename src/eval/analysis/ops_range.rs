use super::*;

pub(super) fn belonging_expr_range(
    eval: &mut Evaluator,
    is_in: bool,
    left: &Expr,
    right: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::Nature(Nature::Bool);
    }
    let cand_range = expr_range(eval, left, env, depth);
    if cand_range.is_empty_enumerated_set() {
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
    }

    // Reasoning from an unknown bound's value-range for `==expr` and `!=expr` (`03_core_language.md`, `05_static_analysis.md`).
    if let ExprKind::Unary {
        op: op @ (UnaryOp::CmpEq | UnaryOp::CmpNe),
        expr: bound_expr,
    } = &right.kind
    {
        let bound_range = expr_range(eval, bound_expr, env, depth);
        if bound_range.is_empty_enumerated_set() {
            return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
        }
        let is_eq_set = *op == UnaryOp::CmpEq;

        // Singleton == singleton
        if let (Value::EnumeratedSet(ca), Value::EnumeratedSet(ba)) = (&cand_range, &bound_range) {
            if ca.0.len() == 1 && ba.0.len() == 1 {
                let eq = same(&ca.0[0], &ba.0[0]);
                let ans = eq ^ !is_eq_set ^ !is_in;
                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(ans)])));
            }
        }

        // Disjoint value-ranges -> `==expr` is always false, `!=expr` is always true
        let disjoint = sets::belongs_range(
            eval,
            &bound_range,
            &cand_range,
            eval.config.proof_budget,
            None,
        )
        .ok()
            == Some(sets::BelongsRange::AlwaysFalse)
            || sets::belongs_range(
                eval,
                &cand_range,
                &bound_range,
                eval.config.proof_budget,
                None,
            )
            .ok()
                == Some(sets::BelongsRange::AlwaysFalse);
        if disjoint {
            let ans = (!is_eq_set) ^ !is_in;
            return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(ans)])));
        }
    }

    if let Some(target_set) = eval_static_const(eval, right, env) {
        if sets::is_set(eval, &target_set) && !constraint_depends_on_open_trait(eval, &target_set) {
            if let Ok(br) = sets::belongs_range(
                eval,
                &target_set,
                &cand_range,
                eval.config.proof_budget,
                None,
            ) {
                match br {
                    sets::BelongsRange::AlwaysTrue => {
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(
                            is_in,
                        )])));
                    }

                    sets::BelongsRange::AlwaysFalse => {
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(
                            !is_in,
                        )])));
                    }

                    sets::BelongsRange::Unknown => {}
                }
            }
        }
    }

    Value::Nature(Nature::Bool)
}

pub(super) fn int_neg_range(self_c: &Value) -> Value {
    match extract_int_bounds(self_c) {
        IntBounds::Empty => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
        IntBounds::Interval { lo, hi } => {
            bounds_to_int_set(hi.map(|u| u.neg()), lo.map(|l| l.neg()))
        }
        _ => Value::Nature(Nature::Int),
    }
}

pub(super) fn int_binary_arith_range(op: BinaryOp, self_c: &Value, rhs_c: &Value) -> Value {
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

pub(super) fn unary_neg_expr_range(
    eval: &mut Evaluator,
    inner: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    let r_range = expr_range(eval, inner, env, depth);
    if r_range.is_empty_enumerated_set() {
        return r_range;
    }

    let Some(tr) = eval.registry.neg_trait.clone() else {
        return int_neg_range(&r_range);
    };

    let Ok(ns_val) = sets::natures_in_set(eval, &r_range, eval.config.proof_budget, None) else {
        return Value::UniversalSet;
    };
    let Value::EnumeratedSet(ns) = ns_val else {
        return Value::UniversalSet;
    };
    if ns.0.is_empty() {
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
    }

    let mut acc: Option<Value> = None;
    for nat_val in &ns.0 {
        let Value::Nature(nat) = nat_val else {
            return Value::UniversalSet;
        };
        let part = if matches!(nat, Nature::Int) && eval.registry.implements(&tr, &Nature::Int) {
            int_neg_range(&r_range)
        } else if let Some(impl_sv) = eval.registry.get_implementation(&tr, nat) {
            let Some(op_fn) = impl_sv.members.get("neg").cloned() else {
                return Value::UniversalSet;
            };
            let self_narrowed = if ns.0.len() == 1 {
                r_range.clone()
            } else {
                Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                    r_range.clone(),
                    Value::Nature(nat.clone()),
                )))
            };
            let mut fields = BTreeMap::new();
            fields.insert("self".to_string(), self_narrowed);
            let arg_shape = Value::Shape(Rc::new(Shape {
                fields,
                predicate: None,
            }));
            callable_value_result_space(eval, &op_fn, &arg_shape, depth)
        } else if eval.registry.is_pair_absence_permanent(&tr, nat) {
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        } else {
            return Value::UniversalSet;
        };
        acc = Some(match acc {
            None => part,
            Some(prev) => union_ranges(prev, part),
        });
    }
    acc.unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())))
}

pub(super) fn binary_arith_expr_range(
    eval: &mut Evaluator,
    op: BinaryOp,
    left: &Expr,
    right: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    let l_range = expr_range(eval, left, env, depth);
    let r_range = expr_range(eval, right, env, depth);
    if l_range.is_empty_enumerated_set() {
        return l_range;
    }

    let (trait_opt, method_name) = match op {
        BinaryOp::Add => (eval.registry.add_trait.clone(), "add"),
        BinaryOp::Sub => (eval.registry.sub_trait.clone(), "sub"),
        BinaryOp::Mul => (eval.registry.mul_trait.clone(), "mul"),
        BinaryOp::Div => (eval.registry.div_trait.clone(), "div"),
        BinaryOp::Mod => (eval.registry.rem_trait.clone(), "rem"),
        _ => return Value::UniversalSet,
    };
    let Some(tr) = trait_opt else {
        return int_binary_arith_range(op, &l_range, &r_range);
    };

    let Ok(ns_val) = sets::natures_in_set(eval, &l_range, eval.config.proof_budget, None) else {
        return Value::UniversalSet;
    };
    let Value::EnumeratedSet(ns) = ns_val else {
        return Value::UniversalSet;
    };
    if ns.0.is_empty() {
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
    }

    let mut acc: Option<Value> = None;
    for nat_val in &ns.0 {
        let Value::Nature(nat) = nat_val else {
            return Value::UniversalSet;
        };
        let part = if matches!(nat, Nature::Int) && eval.registry.implements(&tr, &Nature::Int) {
            int_binary_arith_range(op, &l_range, &r_range)
        } else if let Some(impl_sv) = eval.registry.get_implementation(&tr, nat) {
            let Some(op_fn) = impl_sv.members.get(method_name).cloned() else {
                return Value::UniversalSet;
            };
            let self_narrowed = if ns.0.len() == 1 {
                l_range.clone()
            } else {
                Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                    l_range.clone(),
                    Value::Nature(nat.clone()),
                )))
            };
            let mut fields = BTreeMap::new();
            fields.insert("self".to_string(), self_narrowed);
            fields.insert("rhs".to_string(), r_range.clone());
            let arg_shape = Value::Shape(Rc::new(Shape {
                fields,
                predicate: None,
            }));
            callable_value_result_space(eval, &op_fn, &arg_shape, depth)
        } else if eval.registry.is_pair_absence_permanent(&tr, nat) {
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        } else {
            return Value::UniversalSet;
        };
        acc = Some(match acc {
            None => part,
            Some(prev) => union_ranges(prev, part),
        });
    }
    acc.unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())))
}

fn extract_deref_target_constraints(set: &Value, out: &mut Vec<Value>) {
    match set {
        Value::DerefSet(ds) => out.push(ds.0.clone()),
        Value::ComposedSet(cs) => {
            if let ComposedSet::Intersection(a, b) = cs.as_ref() {
                extract_deref_target_constraints(a, out);
                extract_deref_target_constraints(b, out);
            }
        }

        _ => {}
    }
}

pub(super) fn deref_expr_range(
    eval: &mut Evaluator,
    inner: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    let inner_r = expr_range(eval, inner, env, depth);
    if inner_r.is_empty_enumerated_set() {
        return inner_r;
    }
    let mut target_constraints = Vec::new();
    extract_deref_target_constraints(&inner_r, &mut target_constraints);

    let mut base_range = Value::UniversalSet;
    if let Some(deref_trait) = eval.registry.dereferenceable_trait.clone() {
        if let Ok(Value::EnumeratedSet(ns)) =
            sets::natures_in_set(eval, &inner_r, eval.config.proof_budget, None)
        {
            if ns.0.is_empty() {
                base_range = Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
            } else {
                let mut acc: Option<Value> = None;
                let mut open_unknown = false;
                for nat_val in &ns.0 {
                    let Value::Nature(nat) = nat_val else {
                        open_unknown = true;
                        break;
                    };
                    let part = if let Some(impl_sv) =
                        eval.registry.get_implementation(&deref_trait, nat)
                    {
                        if let Some(deref_fn) = impl_sv.members.get("deref").cloned() {
                            let self_narrowed = if ns.0.len() == 1 {
                                inner_r.clone()
                            } else {
                                Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                                    inner_r.clone(),
                                    Value::Nature(nat.clone()),
                                )))
                            };
                            let mut fields = BTreeMap::new();
                            fields.insert("self".to_string(), self_narrowed);
                            let arg_shape = Value::Shape(Rc::new(Shape {
                                fields,
                                predicate: None,
                            }));
                            callable_value_result_space(eval, &deref_fn, &arg_shape, depth)
                        } else {
                            Value::UniversalSet
                        }
                    } else if eval.registry.is_pair_absence_permanent(&deref_trait, nat) {
                        Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
                    } else {
                        open_unknown = true;
                        break;
                    };
                    acc = Some(match acc {
                        None => part,
                        Some(prev) => union_ranges(prev, part),
                    });
                }
                if !open_unknown {
                    if let Some(r) = acc {
                        base_range = r;
                    }
                }
            }
        }
    }

    for tc in target_constraints {
        base_range = if matches!(base_range, Value::UniversalSet) {
            tc
        } else {
            intersect_constraints(base_range, tc)
        };
    }
    base_range
}

pub(super) fn index_expr_range(
    eval: &mut Evaluator,
    object: &Expr,
    index: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }

    let obj_r = expr_range(eval, object, env, depth);
    let idx_r = expr_range(eval, index, env, depth);
    if obj_r.is_empty_enumerated_set() {
        return obj_r;
    }

    if let Value::SeqOfSet(sos) = &obj_r {
        return sos.0.clone();
    }

    if let Value::TupleShape(ts) = &obj_r {
        if ts.0.is_empty() {
            return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
        }

        if let Value::EnumeratedSet(es) = &idx_r {
            if es.0.is_empty() {
                return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
            }
            let mut acc: Option<Value> = None;
            let mut all_valid = true;
            for v in &es.0 {
                if let Value::Int(i) = v {
                    if let Some(k) = i.to_usize_checked() {
                        if let Some(pos_c) = ts.0.get(k) {
                            acc = Some(match acc {
                                None => pos_c.clone(),
                                Some(prev) => union_ranges(prev, pos_c.clone()),
                            });
                            continue;
                        }
                    }
                }
                all_valid = false;
                break;
            }
            if all_valid {
                if let Some(res) = acc {
                    return res;
                }
            }
        }

        let mut acc = ts.0[0].clone();
        for pos_c in &ts.0[1..] {
            acc = union_ranges(acc, pos_c.clone());
        }
        return acc;
    }

    if let (Value::EnumeratedSet(trs), Value::EnumeratedSet(nats)) = (&obj_r, &idx_r) {
        if !trs.0.is_empty()
            && !nats.0.is_empty()
            && trs.0.iter().all(|v| matches!(v, Value::Trait(_)))
            && nats.0.iter().all(|v| matches!(v, Value::Nature(_)))
        {
            let mut impls = Vec::new();
            let mut all_found = true;
            for tr_v in &trs.0 {
                let Value::Trait(tr) = tr_v else {
                    all_found = false;
                    break;
                };
                for nat_v in &nats.0 {
                    let Value::Nature(nat) = nat_v else {
                        all_found = false;
                        break;
                    };
                    if let Some(sv) = eval.registry.get_implementation(tr, nat) {
                        impls.push(Value::StructValue(sv));
                    } else {
                        all_found = false;
                        break;
                    }
                }
                if !all_found {
                    break;
                }
            }
            if all_found {
                return Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(impls)));
            }
        }
    }

    let Some(index_trait) = eval.registry.indexable_trait.clone() else {
        return if matches!(obj_r, Value::Nature(Nature::String)) {
            Value::Nature(Nature::Char)
        } else {
            Value::UniversalSet
        };
    };

    let Ok(Value::EnumeratedSet(ns)) =
        sets::natures_in_set(eval, &obj_r, eval.config.proof_budget, None)
    else {
        return Value::UniversalSet;
    };
    if ns.0.is_empty() {
        return Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
    }

    let mut acc: Option<Value> = None;
    for nat_val in &ns.0 {
        let Value::Nature(nat) = nat_val else {
            return Value::UniversalSet;
        };
        let part = if let Some(impl_sv) = eval.registry.get_implementation(&index_trait, nat) {
            if let Some(index_fn) = impl_sv.members.get("index").cloned() {
                let self_narrowed = if ns.0.len() == 1 {
                    obj_r.clone()
                } else {
                    Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                        obj_r.clone(),
                        Value::Nature(nat.clone()),
                    )))
                };
                let mut fields = BTreeMap::new();
                fields.insert("self".to_string(), self_narrowed);
                fields.insert("index".to_string(), idx_r.clone());
                let arg_shape = Value::Shape(Rc::new(Shape {
                    fields,
                    predicate: None,
                }));
                callable_value_result_space(eval, &index_fn, &arg_shape, depth)
            } else {
                Value::UniversalSet
            }
        } else if eval.registry.is_pair_absence_permanent(&index_trait, nat) {
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        } else {
            return Value::UniversalSet;
        };
        acc = Some(match acc {
            None => part,
            Some(prev) => union_ranges(prev, part),
        });
    }
    acc.unwrap_or(Value::UniversalSet)
}

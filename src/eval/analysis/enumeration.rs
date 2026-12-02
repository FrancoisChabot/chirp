use super::*;

/// A finiteness certificate for a filter needs normal completion, including
/// the Boolean check. Termination alone also admits panic and error.
pub(in crate::eval) fn normal_belonging_over(
    eval: &Evaluator,
    test: &Value,
    candidates: &Value,
) -> bool {
    normally_belongs(eval, test, candidates, 24)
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
                    if same(candidates, set.domain())
                        || candidate_nature(candidates)
                            .zip(candidate_nature(set.domain()))
                            .is_some_and(|(a, b)| same_nature(&a, &b))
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
    args: &BTreeMap<String, Value>,
    budget: usize,
) -> bool {
    let Computation::PredicateLambda { expr, captures, .. } = predicate else {
        return false;
    };
    let mut scope: HashMap<_, _> = captures
        .iter()
        .map(|(name, value)| {
            (
                name.clone(),
                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![value.clone()]))),
            )
        })
        .collect();
    scope.extend(
        args.iter()
            .map(|(name, constraint)| (name.clone(), constraint.clone())),
    );
    normally_yields(eval, expr, &scope, budget)
        .is_some_and(|range| matches!(candidate_nature(&range), Some(Nature::Bool)))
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
                .all(|value| same_nature(&nature, &value.nature()))
                .then_some(nature)
        }

        Value::PredicateSet(set) => candidate_nature(set.domain()),
        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Intersection(a, b) => candidate_nature(a).or_else(|| candidate_nature(b)),
            ComposedSet::Union(a, b) => {
                let a = candidate_nature(a)?;
                same_nature(&a, &candidate_nature(b)?).then_some(a)
            }
            _ => None,
        },
        _ => None,
    }
}

fn normally_yields(
    eval: &Evaluator,
    expr: &Expr,
    scope: &HashMap<String, Value>,
    budget: usize,
) -> Option<Value> {
    let budget = budget.checked_sub(1)?;
    let yields = |expr| normally_yields(eval, expr, scope, budget);
    let is_bool = |range| matches!(candidate_nature(range), Some(Nature::Bool));
    let is_int = |range| matches!(candidate_nature(range), Some(Nature::Int));
    let boolean_range = || Value::Nature(Nature::Bool);
    match &expr.kind {
        ExprKind::Ident(name) => {
            if let Some(range) = scope.get(name) {
                return Some(range.clone());
            }
        }

        ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } => {
            return is_bool(&yields(expr)?).then(boolean_range);
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => {
            let range = yields(expr)?;
            return is_int(&range).then(|| int_neg_range(&range));
        }
        ExprKind::Binary { op, left, right } => {
            let left_range = yields(left)?;
            if matches!(op, BinaryOp::And | BinaryOp::Or) {
                if !is_bool(&left_range) {
                    return None;
                }
                if let Some(Value::Bool(value)) = eval_static_const(eval, left, scope) {
                    if (value && *op == BinaryOp::Or) || (!value && *op == BinaryOp::And) {
                        return Some(boolean_range());
                    }
                }
            }
            let right_range = yields(right)?;
            match op {
                BinaryOp::Eq | BinaryOp::Ne => return Some(boolean_range()),
                BinaryOp::And | BinaryOp::Or => return is_bool(&right_range).then(boolean_range),
                BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                    let nature = candidate_nature(&left_range)?;
                    return (same_nature(&nature, &candidate_nature(&right_range)?)
                        && sets::is_orderable_nature(eval, &nature))
                    .then(boolean_range);
                }

                BinaryOp::In | BinaryOp::NotIn => {
                    let set = eval_static_const(eval, right, scope)?;
                    return normally_belongs(eval, &set, &left_range, budget).then(boolean_range);
                }
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                    if !is_int(&left_range) || !is_int(&right_range) {
                        return None;
                    }
                    if matches!(op, BinaryOp::Div | BinaryOp::Mod)
                        && !matches!(eval_static_const(eval, right, scope), Some(Value::Int(value)) if !value.is_zero())
                    {
                        return None;
                    }
                    return Some(int_binary_arith_range(*op, &left_range, &right_range));
                }

                _ => {}
            }
        }

        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            if !is_bool(&yields(cond)?) {
                return None;
            }
            if let Some(Value::Bool(value)) = eval_static_const(eval, cond, scope) {
                return yields(if value { then_expr } else { else_expr });
            }
            return Some(union_ranges(yields(then_expr)?, yields(else_expr)?));
        }

        ExprKind::DoBlock {
            label: None,
            constraint: None,
            entries,
            tail: Some(tail),
        } => {
            let mut local = scope.clone();
            for entry in entries {
                let StmtKind::Let {
                    name,
                    modifiers,
                    constraint: None,
                    init,
                } = &entry.kind
                else {
                    return None;
                };
                if modifiers.is_mut {
                    return None;
                }
                let range = normally_yields(eval, init, &local, budget)?;
                local.insert(name.clone(), range);
            }
            return normally_yields(eval, tail, &local, budget);
        }

        ExprKind::Call { callee, args } => {
            return normally_yields_call(eval, callee, args, scope, budget);
        }

        _ => {}
    }
    eval_static_const(eval, expr, scope)
        .map(|value| Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![value]))))
}

fn range_satisfies_constraint(range: &Value, constraint: &Value) -> bool {
    match constraint {
        Value::UniversalSet => true,
        Value::Nature(expected) => {
            candidate_nature(range).is_some_and(|actual| same_nature(&actual, expected))
        }
        _ => same(range, constraint),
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

fn bind_normal_call_args(
    eval: &Evaluator,
    args: &CallArgs,
    param_space: &Shape,
    param_order: &[String],
    param_defaults: &Record,
    scope: &HashMap<String, Value>,
    budget: usize,
) -> Option<HashMap<String, Value>> {
    if param_space.predicate.is_some() {
        return None;
    }
    let mut bound: HashMap<String, Value> = HashMap::new();
    match args {
        CallArgs::Empty => {}
        CallArgs::Named(fields) => {
            for f in fields {
                if bound.contains_key(&f.name) || !param_space.fields.contains_key(&f.name) {
                    return None;
                }
                let range = normally_yields(eval, &f.value, scope, budget)?;
                bound.insert(f.name.clone(), range);
            }
        }
        CallArgs::Positional { unnamed, named } => {
            for f in named {
                if bound.contains_key(&f.name) || !param_space.fields.contains_key(&f.name) {
                    return None;
                }
                let range = normally_yields(eval, &f.value, scope, budget)?;
                bound.insert(f.name.clone(), range);
            }
            let remaining: Vec<&String> = param_order
                .iter()
                .filter(|name| !bound.contains_key(*name))
                .collect();
            if unnamed.len() > remaining.len() {
                return None;
            }
            for (expr, name) in unnamed.iter().zip(remaining) {
                let range = normally_yields(eval, expr, scope, budget)?;
                bound.insert(name.clone(), range);
            }
        }
        CallArgs::Spread { .. } => return None,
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

fn normally_yields_call(
    eval: &Evaluator,
    callee: &Expr,
    args: &CallArgs,
    scope: &HashMap<String, Value>,
    budget: usize,
) -> Option<Value> {
    let Value::Computation(comp) = eval_static_const(eval, callee, scope)? else {
        return None;
    };
    match comp.as_ref() {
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
            let _bound = bind_normal_call_args(
                eval,
                args,
                param_space,
                param_order,
                param_defaults,
                scope,
                budget,
            )?;
            Some(ranges::native_result_space(eval, *id))
        }
        Computation::UserLambda {
            param_space,
            param_order,
            param_defaults,
            captures,
            result_constraint,
            body,
            ..
        } => {
            let StmtKind::Expr(body_expr) = &body.kind else {
                return None;
            };
            let bound = bind_normal_call_args(
                eval,
                args,
                param_space,
                param_order,
                param_defaults,
                scope,
                budget,
            )?;
            let mut call_scope: HashMap<String, Value> = captures
                .iter()
                .map(|(name, value)| {
                    (
                        name.clone(),
                        Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![value.clone()]))),
                    )
                })
                .collect();
            call_scope.extend(bound);
            let yielded = normally_yields(eval, body_expr, &call_scope, budget)?;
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

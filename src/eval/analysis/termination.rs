use super::*;

/// Conservative termination check (`_is_terminating`).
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
            expr,
            captures,
            param_space,
            ..
        } => {
            let cap_map: HashMap<&str, &Value> =
                captures.iter().map(|(k, v)| (k.as_str(), v)).collect();
            let param_map: HashMap<&str, &Value> = param_space
                .fields
                .iter()
                .map(|(k, v)| (k.as_str(), v))
                .collect();
            expr_is_terminating(eval, expr, &cap_map, &param_map)
        }

        Computation::UserLambda {
            body,
            captures,
            param_space,
            result_constraint,
            ..
        } => {
            let cap_map: HashMap<&str, &Value> =
                captures.iter().map(|(k, v)| (k.as_str(), v)).collect();
            let param_map: HashMap<&str, &Value> = param_space
                .fields
                .iter()
                .map(|(k, v)| (k.as_str(), v))
                .collect();
            stmt_is_terminating(eval, body, &cap_map, &param_map)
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
    let Computation::UserLambda { body, .. } = result.computation.as_ref() else {
        return false;
    };
    let StmtKind::Expr(expr) = &body.kind else {
        return false;
    };
    matches!(expr.kind, ExprKind::EnumeratedSet(_))
        && is_terminating(eval, &Value::Computation(result.computation.clone()))
}

fn stmt_is_terminating(
    eval: &Evaluator,
    stmt: &Stmt,
    caps: &HashMap<&str, &Value>,
    params: &HashMap<&str, &Value>,
) -> bool {
    match &stmt.kind {
        StmtKind::Let {
            constraint, init, ..
        } => {
            constraint
                .as_ref()
                .is_none_or(|c| expr_is_terminating(eval, c, caps, params))
                && expr_is_terminating(eval, init, caps, params)
        }

        StmtKind::LetDestructure { items, init, .. } => {
            items.iter().all(|i| {
                i.constraint
                    .as_ref()
                    .is_none_or(|c| expr_is_terminating(eval, c, caps, params))
            }) && expr_is_terminating(eval, init, caps, params)
        }

        StmtKind::Assign { path, value, .. } => {
            path.iter().all(|seg| match seg {
                ast::PathSegment::Field(_) => true,
                ast::PathSegment::Index(idx) => expr_is_terminating(eval, idx, caps, params),
            }) && expr_is_terminating(eval, value, caps, params)
        }

        StmtKind::Expr(e) => expr_is_terminating(eval, e, caps, params),
        StmtKind::Block { entries, .. } => entries
            .iter()
            .all(|s| stmt_is_terminating(eval, s, caps, params)),
        StmtKind::While { .. } | StmtKind::For { .. } => false,
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_is_terminating(eval, cond, caps, params)
                && stmt_is_terminating(eval, then_branch, caps, params)
                && else_branch
                    .as_ref()
                    .is_none_or(|e| stmt_is_terminating(eval, e, caps, params))
        }

        StmtKind::Match { subject, arms } => {
            expr_is_terminating(eval, subject, caps, params)
                && arms.iter().all(|a| {
                    expr_is_terminating(eval, &a.selector, caps, params)
                        && stmt_is_terminating(eval, &a.body, caps, params)
                })
        }

        StmtKind::Impl { .. } => false,
    }
}

fn is_known_int_expr(
    eval: &Evaluator,
    expr: &Expr,
    caps: &HashMap<&str, &Value>,
    params: &HashMap<&str, &Value>,
) -> bool {
    match &expr.kind {
        ExprKind::IntLit(_) => true,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => is_known_int_expr(eval, inner, caps, params),
        ExprKind::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod,
            left,
            right,
        } => {
            is_known_int_expr(eval, left, caps, params)
                && is_known_int_expr(eval, right, caps, params)
        }
        ExprKind::Ident(name) => {
            if let Some(c) = params.get(name.as_str()) {
                return is_known_int_constraint(c);
            }
            if let Some(v) = caps.get(name.as_str()) {
                return matches!(v, Value::Int(_));
            }
            if let Some(b) = eval.env.globals.get(name) {
                return matches!(b.value, Value::Int(_));
            }
            false
        }

        _ => false,
    }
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

fn expr_is_terminating(
    eval: &Evaluator,
    expr: &Expr,
    caps: &HashMap<&str, &Value>,
    params: &HashMap<&str, &Value>,
) -> bool {
    match &expr.kind {
        ExprKind::Ident(_)
        | ExprKind::LabelSet(_)
        | ExprKind::IntLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::EnumDef { .. } => true,
        ExprKind::Unary {
            op: UnaryOp::Deref, ..
        } => false,
        ExprKind::Unary { expr: inner, .. } => expr_is_terminating(eval, inner, caps, params),
        ExprKind::Binary { op, left, right } => {
            if matches!(op, BinaryOp::In | BinaryOp::NotIn) {
                return false;
            }
            if matches!(op, BinaryOp::Add | BinaryOp::Sub) {
                let trait_opt = if *op == BinaryOp::Add {
                    &eval.registry.add_trait
                } else {
                    &eval.registry.sub_trait
                };
                if trait_opt.is_some() && !is_known_int_expr(eval, left, caps, params) {
                    return false;
                }
            }
            expr_is_terminating(eval, left, caps, params)
                && expr_is_terminating(eval, right, caps, params)
        }

        ExprKind::Member { object, .. } => expr_is_terminating(eval, object, caps, params),
        ExprKind::Index { .. } => eval.registry.indexable_trait.is_none(),
        ExprKind::EnumeratedSet(items)
        | ExprKind::TupleLit(items)
        | ExprKind::TupleShapeExpr(items) => items
            .iter()
            .all(|e| expr_is_terminating(eval, e, caps, params)),
        ExprKind::RecordLit(fields) => fields
            .iter()
            .all(|f| expr_is_terminating(eval, &f.value, caps, params)),
        ExprKind::RecordUpdate { base, overrides } => {
            expr_is_terminating(eval, base, caps, params)
                && overrides
                    .iter()
                    .all(|f| expr_is_terminating(eval, &f.value, caps, params))
        }

        ExprKind::PredicateSet { domain, .. } => domain
            .as_ref()
            .is_none_or(|d| expr_is_terminating(eval, d, caps, params)),
        ExprKind::ShapeExpr { fields, .. } => fields
            .iter()
            .all(|f| expr_is_terminating(eval, &f.constraint, caps, params)),
        ExprKind::StructDef { slots, .. } => slots.iter().all(|s| {
            expr_is_terminating(eval, &s.constraint, caps, params)
                && s.default
                    .as_ref()
                    .is_none_or(|d| expr_is_terminating(eval, d, caps, params))
        }),
        ExprKind::TraitDef(td) => td.slots.iter().all(|s| {
            expr_is_terminating(eval, &s.constraint, caps, params)
                && s.default
                    .as_ref()
                    .is_none_or(|d| expr_is_terminating(eval, d, caps, params))
        }),
        ExprKind::Mutual(_) => false,
        ExprKind::Lambda {
            params: lparams,
            result_constraint,
            ..
        } => {
            lparams.iter().all(|p| {
                p.constraint
                    .as_ref()
                    .is_none_or(|c| expr_is_terminating(eval, c, caps, params))
                    && p.default
                        .as_ref()
                        .is_none_or(|d| expr_is_terminating(eval, d, caps, params))
            }) && result_constraint
                .as_ref()
                .is_none_or(|r| r.dependent || expr_is_terminating(eval, r, caps, params))
        }

        ExprKind::ParamSpace {
            params: cparams, ..
        } => cparams.iter().all(|p| {
            p.constraint
                .as_ref()
                .is_none_or(|c| expr_is_terminating(eval, c, caps, params))
                && p.default
                    .as_ref()
                    .is_none_or(|d| expr_is_terminating(eval, d, caps, params))
        }),

        ExprKind::SignatureArrow { lhs, rhs } => {
            expr_is_terminating(eval, lhs, caps, params)
                && (rhs.dependent || expr_is_terminating(eval, rhs, caps, params))
        }

        ExprKind::ProcedureSignature { params: p } => expr_is_terminating(eval, p, caps, params),

        ExprKind::DoBlock {
            constraint,
            entries,
            tail,
            ..
        } => {
            let empty_params = HashMap::new();
            constraint
                .as_ref()
                .is_none_or(|c| expr_is_terminating(eval, c, caps, params))
                && entries
                    .iter()
                    .all(|s| stmt_is_terminating(eval, s, caps, &empty_params))
                && tail
                    .as_ref()
                    .is_none_or(|t| expr_is_terminating(eval, t, caps, &empty_params))
        }

        ExprKind::Return { value } | ExprKind::Break { value, .. } => value
            .as_ref()
            .is_none_or(|v| expr_is_terminating(eval, v, caps, params)),
        ExprKind::Continue { .. } => true,
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_is_terminating(eval, cond, caps, params)
                && expr_is_terminating(eval, then_expr, caps, params)
                && expr_is_terminating(eval, else_expr, caps, params)
        }

        ExprKind::MatchExpr { subject, arms } => {
            expr_is_terminating(eval, subject, caps, params)
                && arms.iter().all(|a| {
                    expr_is_terminating(eval, &a.selector, caps, params)
                        && expr_is_terminating(eval, &a.body, caps, params)
                })
        }

        ExprKind::Call { callee, args } => {
            let args_term = match args {
                CallArgs::Empty => true,
                CallArgs::Named(fs) => fs
                    .iter()
                    .all(|f| expr_is_terminating(eval, &f.value, caps, params)),
                CallArgs::Positional { unnamed, named } => {
                    unnamed
                        .iter()
                        .all(|e| expr_is_terminating(eval, e, caps, params))
                        && named
                            .iter()
                            .all(|f| expr_is_terminating(eval, &f.value, caps, params))
                }

                CallArgs::Spread { base, overrides } => {
                    expr_is_terminating(eval, base, caps, params)
                        && overrides
                            .iter()
                            .all(|f| expr_is_terminating(eval, &f.value, caps, params))
                }
            };
            if !args_term || !expr_is_terminating(eval, callee, caps, params) {
                return false;
            }
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(cap_v) = caps.get(name.as_str()) {
                    return is_terminating(eval, cap_v);
                }
                if let Some(b) = eval.env.globals.get(name) {
                    return is_terminating(eval, &b.value);
                }
            }
            false
        }

        ExprKind::Pipe {
            lhs,
            callee,
            unnamed,
            named,
            ..
        } => {
            if !expr_is_terminating(eval, lhs, caps, params)
                || !expr_is_terminating(eval, callee, caps, params)
                || !unnamed
                    .iter()
                    .all(|e| expr_is_terminating(eval, e, caps, params))
                || !named
                    .iter()
                    .all(|f| expr_is_terminating(eval, &f.value, caps, params))
            {
                return false;
            }
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(cap_v) = caps.get(name.as_str()) {
                    return is_terminating(eval, cap_v);
                }
                if let Some(b) = eval.env.globals.get(name) {
                    return is_terminating(eval, &b.value);
                }
            }
            false
        }
    }
}

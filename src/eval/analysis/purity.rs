use super::*;

/// Conservative purity check (`_is_pure`).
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
    visited: &mut Vec<crate::model::RecursiveKey>,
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
            expr_is_pure(eval, expr, &cap_map, &param_map, visited)
        }

        Computation::UserLambda {
            body,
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
            stmt_is_pure(eval, body, &cap_map, &param_map, visited)
        }
    }
}

fn pure_statement_scope<'a>(
    eval: &Evaluator,
    entries: &'a [Stmt],
    caps: &HashMap<&str, &Value>,
    params: &HashMap<&'a str, &'a Value>,
    visited: &mut Vec<crate::model::RecursiveKey>,
) -> Option<HashMap<&'a str, &'a Value>> {
    let mut scope = params.clone();
    for statement in entries {
        if !stmt_is_pure(eval, statement, caps, &scope, visited) {
            return None;
        }
        match &statement.kind {
            StmtKind::Let { name, .. } => {
                scope.insert(name, &Value::UniversalSet);
            }
            StmtKind::LetDestructure { items, .. } => {
                scope.extend(
                    items
                        .iter()
                        .map(|item| (item.local.as_str(), &Value::UniversalSet)),
                );
            }

            _ => {}
        }
    }
    Some(scope)
}

fn stmt_is_pure(
    eval: &Evaluator,
    stmt: &Stmt,
    caps: &HashMap<&str, &Value>,
    params: &HashMap<&str, &Value>,
    visited: &mut Vec<crate::model::RecursiveKey>,
) -> bool {
    match &stmt.kind {
        StmtKind::Let {
            constraint, init, ..
        } => {
            constraint
                .as_ref()
                .is_none_or(|c| expr_is_pure(eval, c, caps, params, visited))
                && expr_is_pure(eval, init, caps, params, visited)
        }

        StmtKind::LetDestructure { items, init, .. } => {
            items.iter().all(|i| {
                i.constraint
                    .as_ref()
                    .is_none_or(|c| expr_is_pure(eval, c, caps, params, visited))
            }) && expr_is_pure(eval, init, caps, params, visited)
        }

        StmtKind::Assign { path, value, .. } => {
            // In Chirp, captures are by-value so any reassignable binding is local to this invocation!
            path.iter().all(|seg| match seg {
                ast::PathSegment::Field(_) => true,
                ast::PathSegment::Index(idx) => expr_is_pure(eval, idx, caps, params, visited),
            }) && expr_is_pure(eval, value, caps, params, visited)
        }

        StmtKind::Expr(e) => expr_is_pure(eval, e, caps, params, visited),
        StmtKind::Block { entries, .. } => {
            pure_statement_scope(eval, entries, caps, params, visited).is_some()
        }
        StmtKind::While { cond, body, .. } => {
            expr_is_pure(eval, cond, caps, params, visited)
                && stmt_is_pure(eval, body, caps, params, visited)
        }
        StmtKind::For {
            var, source, body, ..
        } => {
            let mut inner = params.clone();
            inner.insert(var, &Value::UniversalSet);
            expr_is_pure(eval, source, caps, params, visited)
                && stmt_is_pure(eval, body, caps, &inner, visited)
        }

        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_is_pure(eval, cond, caps, params, visited)
                && stmt_is_pure(eval, then_branch, caps, params, visited)
                && else_branch
                    .as_ref()
                    .is_none_or(|e| stmt_is_pure(eval, e, caps, params, visited))
        }

        StmtKind::Match { subject, arms } => {
            expr_is_pure(eval, subject, caps, params, visited)
                && arms.iter().all(|a| {
                    expr_is_pure(eval, &a.selector, caps, params, visited)
                        && stmt_is_pure(eval, &a.body, caps, params, visited)
                })
        }

        StmtKind::Impl { .. } => false,
    }
}

fn expr_is_established_origin(
    eval: &Evaluator,
    expr: &Expr,
    caps: &HashMap<&str, &Value>,
    params: &HashMap<&str, &Value>,
) -> bool {
    if let ExprKind::Ident(name) = &expr.kind {
        if let Some(cap_v) = caps.get(name.as_str()) {
            return matches!(cap_v, Value::Origin(_));
        }
        if let Some(param_c) = params.get(name.as_str()) {
            return matches!(param_c, Value::Nature(Nature::Origin));
        }
        if let Some(b) = eval.env.globals.get(name) {
            return matches!(b.value, Value::Origin(_));
        }
    }
    false
}

fn expr_is_pure(
    eval: &Evaluator,
    expr: &Expr,
    caps: &HashMap<&str, &Value>,
    params: &HashMap<&str, &Value>,
    visited: &mut Vec<crate::model::RecursiveKey>,
) -> bool {
    match &expr.kind {
        ExprKind::Ident(_)
        | ExprKind::LabelSet(_)
        | ExprKind::IntLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::EnumDef { .. } => true,
        ExprKind::Unary { expr: inner, .. } => expr_is_pure(eval, inner, caps, params, visited),
        ExprKind::Binary { left, right, .. } => {
            expr_is_pure(eval, left, caps, params, visited)
                && expr_is_pure(eval, right, caps, params, visited)
        }
        ExprKind::Member { object, .. } => expr_is_pure(eval, object, caps, params, visited),
        ExprKind::Index { object, index } => {
            expr_is_pure(eval, object, caps, params, visited)
                && expr_is_pure(eval, index, caps, params, visited)
        }
        ExprKind::EnumeratedSet(items)
        | ExprKind::TupleLit(items)
        | ExprKind::TupleShapeExpr(items) => items
            .iter()
            .all(|e| expr_is_pure(eval, e, caps, params, visited)),
        ExprKind::RecordLit(fields) => fields
            .iter()
            .all(|f| expr_is_pure(eval, &f.value, caps, params, visited)),
        ExprKind::RecordUpdate { base, overrides } => {
            expr_is_pure(eval, base, caps, params, visited)
                && overrides
                    .iter()
                    .all(|f| expr_is_pure(eval, &f.value, caps, params, visited))
        }

        ExprKind::PredicateSet { domain, .. } => domain
            .as_ref()
            .is_none_or(|d| expr_is_pure(eval, d, caps, params, visited)),
        ExprKind::ShapeExpr { fields, .. } => fields
            .iter()
            .all(|f| expr_is_pure(eval, &f.constraint, caps, params, visited)),
        ExprKind::StructDef { slots, .. } => slots.iter().all(|s| {
            expr_is_pure(eval, &s.constraint, caps, params, visited)
                && s.default
                    .as_ref()
                    .is_none_or(|d| expr_is_pure(eval, d, caps, params, visited))
        }),
        ExprKind::TraitDef(td) => td.slots.iter().all(|s| {
            expr_is_pure(eval, &s.constraint, caps, params, visited)
                && s.default
                    .as_ref()
                    .is_none_or(|d| expr_is_pure(eval, d, caps, params, visited))
        }),
        ExprKind::Mutual(m) => m.entries.iter().all(|e| {
            e.constraint
                .as_ref()
                .is_none_or(|c| expr_is_pure(eval, c, caps, params, visited))
                && expr_is_pure(eval, &e.value, caps, params, visited)
        }),
        ExprKind::Lambda {
            params: lparams,
            result_constraint,
            ..
        } => {
            lparams.iter().all(|p| {
                p.constraint
                    .as_ref()
                    .is_none_or(|c| expr_is_pure(eval, c, caps, params, visited))
                    && p.default
                        .as_ref()
                        .is_none_or(|d| expr_is_pure(eval, d, caps, params, visited))
            }) && result_constraint
                .as_ref()
                .is_none_or(|r| r.dependent || expr_is_pure(eval, r, caps, params, visited))
        }

        ExprKind::ParamSpace {
            params: sparams, ..
        } => sparams.iter().all(|p| {
            p.constraint
                .as_ref()
                .is_none_or(|c| expr_is_pure(eval, c, caps, params, visited))
                && p.default
                    .as_ref()
                    .is_none_or(|d| expr_is_pure(eval, d, caps, params, visited))
        }),

        ExprKind::SignatureArrow { lhs, rhs } => {
            expr_is_pure(eval, lhs, caps, params, visited)
                && (rhs.dependent || expr_is_pure(eval, rhs, caps, params, visited))
        }

        ExprKind::ProcedureSignature { params: p } => expr_is_pure(eval, p, caps, params, visited),

        ExprKind::DoBlock {
            constraint,
            entries,
            tail,
            ..
        } => {
            constraint
                .as_ref()
                .is_none_or(|c| expr_is_pure(eval, c, caps, params, visited))
                && pure_statement_scope(eval, entries, caps, params, visited).is_some_and(|scope| {
                    tail.as_ref()
                        .is_none_or(|t| expr_is_pure(eval, t, caps, &scope, visited))
                })
        }

        ExprKind::Return { value } | ExprKind::Break { value, .. } => value
            .as_ref()
            .is_none_or(|v| expr_is_pure(eval, v, caps, params, visited)),
        ExprKind::Continue { .. } => true,
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_is_pure(eval, cond, caps, params, visited)
                && expr_is_pure(eval, then_expr, caps, params, visited)
                && expr_is_pure(eval, else_expr, caps, params, visited)
        }

        ExprKind::MatchExpr { subject, arms } => {
            expr_is_pure(eval, subject, caps, params, visited)
                && arms.iter().all(|a| {
                    expr_is_pure(eval, &a.selector, caps, params, visited)
                        && expr_is_pure(eval, &a.body, caps, params, visited)
                })
        }

        ExprKind::Call { callee, args } => {
            let args_pure = match args {
                CallArgs::Empty => true,
                CallArgs::Named(fs) => fs
                    .iter()
                    .all(|f| expr_is_pure(eval, &f.value, caps, params, visited)),
                CallArgs::Positional { unnamed, named } => {
                    unnamed
                        .iter()
                        .all(|e| expr_is_pure(eval, e, caps, params, visited))
                        && named
                            .iter()
                            .all(|f| expr_is_pure(eval, &f.value, caps, params, visited))
                }

                CallArgs::Spread { base, overrides } => {
                    expr_is_pure(eval, base, caps, params, visited)
                        && overrides
                            .iter()
                            .all(|f| expr_is_pure(eval, &f.value, caps, params, visited))
                }
            };
            if !args_pure || !expr_is_pure(eval, callee, caps, params, visited) {
                return false;
            }
            if let ExprKind::Ident(name) = &callee.kind {
                if params.contains_key(name.as_str()) {
                    return false;
                }
                let target_val = caps
                    .get(name.as_str())
                    .copied()
                    .or_else(|| eval.env.globals.get(name).map(|b| &b.value));
                if let Some(tv) = target_val {
                    if is_callee_value_pure(eval, tv, visited) {
                        return true;
                    }

                    // Nominal definition factories (`_make_struct`, `_make_enum`, `_make_trait`)
                    // are pure when supplied an explicit `origin` established to belong to `_origin`.
                    if let Value::Computation(comp) = tv {
                        if matches!(
                            comp.as_ref(),
                            Computation::Native {
                                id: NativeId::NaturesMakeStruct
                                    | NativeId::NaturesMakeEnum
                                    | NativeId::TraitsMake,
                                ..
                            }
                        ) {
                            let named_fs = match args {
                                CallArgs::Named(fs) => Some(fs.as_slice()),
                                CallArgs::Positional { named, .. } => Some(named.as_slice()),
                                _ => None,
                            };
                            if let Some(fs) = named_fs {
                                if let Some(origin_arg) = fs.iter().find(|f| f.name == "origin") {
                                    return expr_is_established_origin(
                                        eval,
                                        &origin_arg.value,
                                        caps,
                                        params,
                                    );
                                }
                            }
                        }
                    }
                    return false;
                }
            }

            // Curried `_interface_of(T)(N)` is pure when `T` is pure
            if let ExprKind::Call {
                callee: inner_callee,
                ..
            } = &callee.kind
            {
                if let ExprKind::Ident(name) = &inner_callee.kind {
                    if name == "_interface_of" {
                        return true;
                    }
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
            if !expr_is_pure(eval, lhs, caps, params, visited)
                || !expr_is_pure(eval, callee, caps, params, visited)
                || !unnamed
                    .iter()
                    .all(|e| expr_is_pure(eval, e, caps, params, visited))
                || !named
                    .iter()
                    .all(|f| expr_is_pure(eval, &f.value, caps, params, visited))
            {
                return false;
            }
            if let ExprKind::Ident(name) = &callee.kind {
                if params.contains_key(name.as_str()) {
                    return false;
                }
                let target_val = caps
                    .get(name.as_str())
                    .copied()
                    .or_else(|| eval.env.globals.get(name).map(|b| &b.value));
                if let Some(tv) = target_val {
                    return is_callee_value_pure(eval, tv, visited);
                }
            }
            false
        }
    }
}

fn is_callee_value_pure(
    eval: &Evaluator,
    v: &Value,
    visited: &mut Vec<crate::model::RecursiveKey>,
) -> bool {
    match v {
        Value::Computation(c) => is_comp_pure_inner(eval, c, visited),
        Value::Nature(_) => true, // Nature construction is pure
        _ => false,
    }
}

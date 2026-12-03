use super::*;

fn constraint_implies_value_producer(c: &Value) -> bool {
    match c {
        Value::Signature(sig) => sig.result.is_some(),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                constraint_implies_value_producer(a) || constraint_implies_value_producer(b)
            }
            _ => false,
        },
        _ => false,
    }
}

pub(super) fn extract_constraint_result_bound(c: &Value) -> Option<Value> {
    match c {
        Value::Signature(sig) => sig
            .result
            .as_ref()
            .and_then(ResultConstraint::fixed)
            .cloned(),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => match (
                extract_constraint_result_bound(a),
                extract_constraint_result_bound(b),
            ) {
                (Some(ra), Some(rb)) => Some(intersect_constraints(ra, rb)),
                (Some(r), None) | (None, Some(r)) => Some(r),
                (None, None) => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// Checks whether a value is definitively a value producer (`Some(true)`), definitively NOT
/// a value producer (`Some(false)`), or undecided (`None`).
pub fn classify_value_producer(eval: &Evaluator, v: &Value) -> Option<bool> {
    let mut visited = Vec::new();
    classify_value_producer_inner(eval, v, &mut visited)
}

fn classify_value_producer_inner(
    eval: &Evaluator,
    v: &Value,
    visited: &mut Vec<crate::model::RecursiveKey>,
) -> Option<bool> {
    match v {
        Value::Computation(comp) => match comp.as_ref() {
            Computation::Native { id, .. } => Some(id.is_value_producer()),
            Computation::Ffi(ffi) => Some(ffi.result_constraint.is_some()),
            Computation::PredicateLambda { .. } => Some(true),
            Computation::RecursiveKnot { key, .. } => {
                if let Some(dc) = comp.declared_constraint() {
                    if constraint_implies_value_producer(&dc) {
                        return Some(true);
                    }
                }
                if visited
                    .iter()
                    .any(|k| crate::model::same::same_recursive_key(k, key))
                {
                    return Some(true);
                }
                let resolved = comp.try_target()?;
                visited.push(key.clone());
                let res =
                    classify_value_producer_inner(eval, &Value::Computation(resolved), visited);
                visited.pop();
                res
            }

            Computation::UserLambda { body, captures, .. } => {
                let cap_map: HashMap<&str, &Value> =
                    captures.iter().map(|(k, v)| (k.as_str(), v)).collect();
                classify_stmt_value_producer(eval, body, &cap_map, visited)
            }
        },
        Value::Nature(_) => Some(true),
        other => {
            if let Some(callable_trait) = &eval.registry.callable_trait {
                if let Some(impl_sv) = eval
                    .registry
                    .get_implementation(callable_trait, &other.nature())
                {
                    if let Some(invoke_fn) = impl_sv.members.get("invoke") {
                        return classify_value_producer_inner(eval, invoke_fn, visited);
                    }
                }
            }
            None
        }
    }
}

pub fn is_value_producer(eval: &Evaluator, v: &Value) -> bool {
    classify_value_producer(eval, v) == Some(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReturnFlow {
    /// Every path exits the enclosing lambda via `return expr;` (with no bare `return;`).
    AlwaysReturnsValue,
    /// Contains a reachable bare `return;` (exits the enclosing lambda with `NoValue`).
    MayBareReturn,
    /// May complete normally without executing `return` (and has no bare `return;`).
    MayFallThrough,
    /// Always exits via `break`/`continue` (not `return`), with no bare `return;`.
    AlwaysOtherExit,
}

fn combine_return_branches(a: ReturnFlow, b: ReturnFlow) -> ReturnFlow {
    match (a, b) {
        (ReturnFlow::MayBareReturn, _) | (_, ReturnFlow::MayBareReturn) => {
            ReturnFlow::MayBareReturn
        }
        (ReturnFlow::AlwaysReturnsValue, ReturnFlow::AlwaysReturnsValue) => {
            ReturnFlow::AlwaysReturnsValue
        }
        (ReturnFlow::MayFallThrough, _) | (_, ReturnFlow::MayFallThrough) => {
            ReturnFlow::MayFallThrough
        }
        _ => ReturnFlow::AlwaysOtherExit,
    }
}

fn stmt_contains_bare_return(stmt: &Stmt) -> bool {
    match &stmt.kind {
        StmtKind::Let {
            constraint, init, ..
        } => {
            constraint.as_ref().is_some_and(expr_contains_bare_return)
                || expr_contains_bare_return(init)
        }
        StmtKind::LetDestructure { items, init, .. } => {
            items
                .iter()
                .any(|i| i.constraint.as_ref().is_some_and(expr_contains_bare_return))
                || expr_contains_bare_return(init)
        }

        StmtKind::Assign { path, value, .. } => {
            path.iter().any(|seg| match seg {
                ast::PathSegment::Field(_) => false,
                ast::PathSegment::Index(idx) => expr_contains_bare_return(idx),
            }) || expr_contains_bare_return(value)
        }

        StmtKind::Expr(value) => expr_contains_bare_return(value),
        StmtKind::Block { entries, .. } => entries.iter().any(stmt_contains_bare_return),
        StmtKind::While { cond, body, .. } => {
            expr_contains_bare_return(cond) || stmt_contains_bare_return(body)
        }
        StmtKind::For { source, body, .. } => {
            expr_contains_bare_return(source) || stmt_contains_bare_return(body)
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_contains_bare_return(cond)
                || stmt_contains_bare_return(then_branch)
                || else_branch
                    .as_deref()
                    .is_some_and(stmt_contains_bare_return)
        }

        StmtKind::Match { subject, arms } => {
            expr_contains_bare_return(subject)
                || arms.iter().any(|a| {
                    expr_contains_bare_return(&a.selector) || stmt_contains_bare_return(&a.body)
                })
        }

        StmtKind::Impl(imp) => {
            expr_contains_bare_return(&imp.trait_expr)
                || expr_contains_bare_return(&imp.target_expr)
                || imp
                    .entries
                    .iter()
                    .any(|e| expr_contains_bare_return(&e.value))
        }
    }
}

fn expr_contains_bare_return(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Return { value: None } => true,
        ExprKind::Return { value: Some(v) } => expr_contains_bare_return(v),
        ExprKind::Break { value, .. } => value.as_deref().is_some_and(expr_contains_bare_return),
        ExprKind::Continue { .. }
        | ExprKind::Ident(_)
        | ExprKind::LabelSet(_)
        | ExprKind::IntLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::EnumDef { .. } => false,
        ExprKind::Unary { expr: inner, .. } => expr_contains_bare_return(inner),
        ExprKind::Binary { left, right, .. } => {
            expr_contains_bare_return(left) || expr_contains_bare_return(right)
        }
        ExprKind::Member { object, .. } => expr_contains_bare_return(object),
        ExprKind::Index { object, index } => {
            expr_contains_bare_return(object) || expr_contains_bare_return(index)
        }
        ExprKind::EnumeratedSet(items)
        | ExprKind::TupleLit(items)
        | ExprKind::TupleShapeExpr(items) => items.iter().any(expr_contains_bare_return),
        ExprKind::RecordLit(fields) => fields.iter().any(|f| expr_contains_bare_return(&f.value)),
        ExprKind::RecordUpdate { base, overrides } => {
            expr_contains_bare_return(base)
                || overrides
                    .iter()
                    .any(|f| expr_contains_bare_return(&f.value))
        }

        ExprKind::PredicateSet { domain, .. } => {
            domain.as_deref().is_some_and(expr_contains_bare_return)
        }
        ExprKind::ShapeExpr { fields, .. } => fields
            .iter()
            .any(|f| expr_contains_bare_return(&f.constraint)),
        ExprKind::StructDef { slots, .. } => slots.iter().any(|s| {
            expr_contains_bare_return(&s.constraint)
                || s.default.as_ref().is_some_and(expr_contains_bare_return)
        }),
        ExprKind::TraitDef(_) => false,
        ExprKind::Mutual(m) => m.entries.iter().any(|e| {
            e.constraint.as_ref().is_some_and(expr_contains_bare_return)
                || expr_contains_bare_return(&e.value)
        }),
        ExprKind::Lambda {
            params,
            result_constraint,
            ..
        } => {
            params.iter().any(|p| {
                p.constraint.as_ref().is_some_and(expr_contains_bare_return)
                    || p.default.as_ref().is_some_and(expr_contains_bare_return)
            }) || result_constraint
                .as_deref()
                .is_some_and(|result| expr_contains_bare_return(&result.expr))
        }

        ExprKind::ParamSpace { params, .. } => params.iter().any(|p| {
            p.constraint.as_ref().is_some_and(expr_contains_bare_return)
                || p.default.as_ref().is_some_and(expr_contains_bare_return)
        }),

        ExprKind::SignatureArrow { lhs, rhs } => {
            expr_contains_bare_return(lhs) || expr_contains_bare_return(&rhs.expr)
        }

        ExprKind::ProcedureSignature { params } => expr_contains_bare_return(params),

        ExprKind::Call { callee, args } => {
            expr_contains_bare_return(callee)
                || match args {
                    CallArgs::Empty => false,
                    CallArgs::Named(fields) => {
                        fields.iter().any(|f| expr_contains_bare_return(&f.value))
                    }
                    CallArgs::Positional { unnamed, named } => {
                        unnamed.iter().any(expr_contains_bare_return)
                            || named.iter().any(|f| expr_contains_bare_return(&f.value))
                    }
                    CallArgs::Spread { base, overrides } => {
                        expr_contains_bare_return(base)
                            || overrides
                                .iter()
                                .any(|f| expr_contains_bare_return(&f.value))
                    }
                }
        }

        ExprKind::Pipe {
            lhs,
            callee,
            unnamed,
            named,
            ..
        } => {
            expr_contains_bare_return(lhs)
                || expr_contains_bare_return(callee)
                || unnamed.iter().any(expr_contains_bare_return)
                || named.iter().any(|f| expr_contains_bare_return(&f.value))
        }

        ExprKind::DoBlock { entries, tail, .. } => {
            entries.iter().any(stmt_contains_bare_return)
                || tail.as_deref().is_some_and(expr_contains_bare_return)
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_contains_bare_return(cond)
                || expr_contains_bare_return(then_expr)
                || expr_contains_bare_return(else_expr)
        }

        ExprKind::MatchExpr { subject, arms } => {
            expr_contains_bare_return(subject)
                || arms.iter().any(|a| {
                    expr_contains_bare_return(&a.selector) || expr_contains_bare_return(&a.body)
                })
        }
    }
}

fn stmt_return_flow(stmt: &Stmt) -> ReturnFlow {
    match &stmt.kind {
        StmtKind::Expr(e) => expr_return_flow(e),
        StmtKind::Let {
            constraint, init, ..
        } => {
            if let Some(c) = constraint {
                match expr_return_flow(c) {
                    ReturnFlow::MayFallThrough => {}
                    other => return other,
                }
            }
            expr_return_flow(init)
        }

        StmtKind::LetDestructure { items, init, .. } => {
            for item in items {
                if let Some(c) = &item.constraint {
                    match expr_return_flow(c) {
                        ReturnFlow::MayFallThrough => {}
                        other => return other,
                    }
                }
            }
            expr_return_flow(init)
        }

        StmtKind::Assign { path, value, .. } => {
            for seg in path {
                if let ast::PathSegment::Index(idx) = seg {
                    match expr_return_flow(idx) {
                        ReturnFlow::MayFallThrough => {}
                        other => return other,
                    }
                }
            }
            expr_return_flow(value)
        }

        StmtKind::Block { entries, .. } => {
            for s in entries {
                match stmt_return_flow(s) {
                    ReturnFlow::MayFallThrough => {}
                    other => return other,
                }
            }
            ReturnFlow::MayFallThrough
        }

        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            match expr_return_flow(cond) {
                ReturnFlow::MayFallThrough => {}
                other => return other,
            }
            let then_flow = stmt_return_flow(then_branch);
            let else_flow = else_branch
                .as_deref()
                .map_or(ReturnFlow::MayFallThrough, stmt_return_flow);
            combine_return_branches(then_flow, else_flow)
        }

        StmtKind::Match { subject, arms } => {
            match expr_return_flow(subject) {
                ReturnFlow::MayFallThrough => {}
                other => return other,
            }
            if arms.iter().any(|a| expr_contains_bare_return(&a.selector)) {
                return ReturnFlow::MayBareReturn;
            }
            let mut iter = arms.iter();
            let Some(first) = iter.next() else {
                return ReturnFlow::MayFallThrough;
            };
            let mut acc = stmt_return_flow(&first.body);
            for arm in iter {
                acc = combine_return_branches(acc, stmt_return_flow(&arm.body));
            }
            acc
        }

        StmtKind::While { cond, body, .. } => {
            if expr_contains_bare_return(cond) || stmt_contains_bare_return(body) {
                ReturnFlow::MayBareReturn
            } else {
                ReturnFlow::MayFallThrough
            }
        }

        StmtKind::For { source, body, .. } => {
            if expr_contains_bare_return(source) || stmt_contains_bare_return(body) {
                ReturnFlow::MayBareReturn
            } else {
                ReturnFlow::MayFallThrough
            }
        }

        StmtKind::Impl(imp) => {
            if expr_contains_bare_return(&imp.trait_expr)
                || expr_contains_bare_return(&imp.target_expr)
                || imp
                    .entries
                    .iter()
                    .any(|e| expr_contains_bare_return(&e.value))
            {
                ReturnFlow::MayBareReturn
            } else {
                ReturnFlow::MayFallThrough
            }
        }
    }
}

fn expr_return_flow(expr: &Expr) -> ReturnFlow {
    match &expr.kind {
        ExprKind::Return { value: Some(v) } => {
            if expr_contains_bare_return(v) {
                ReturnFlow::MayBareReturn
            } else {
                ReturnFlow::AlwaysReturnsValue
            }
        }

        ExprKind::Return { value: None } => ReturnFlow::MayBareReturn,
        ExprKind::Break { value, .. } => {
            if value.as_deref().is_some_and(expr_contains_bare_return) {
                ReturnFlow::MayBareReturn
            } else {
                ReturnFlow::AlwaysOtherExit
            }
        }

        ExprKind::Continue { .. } => ReturnFlow::AlwaysOtherExit,
        ExprKind::DoBlock { entries, tail, .. } => {
            for s in entries {
                match stmt_return_flow(s) {
                    ReturnFlow::MayFallThrough => {}
                    other => return other,
                }
            }
            tail.as_deref()
                .map_or(ReturnFlow::MayFallThrough, expr_return_flow)
        }

        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            match expr_return_flow(cond) {
                ReturnFlow::MayFallThrough => {}
                other => return other,
            }
            combine_return_branches(expr_return_flow(then_expr), expr_return_flow(else_expr))
        }

        ExprKind::MatchExpr { subject, arms } => {
            match expr_return_flow(subject) {
                ReturnFlow::MayFallThrough => {}
                other => return other,
            }
            if arms.iter().any(|a| expr_contains_bare_return(&a.selector)) {
                return ReturnFlow::MayBareReturn;
            }
            let mut iter = arms.iter();
            let Some(first) = iter.next() else {
                return ReturnFlow::MayFallThrough;
            };
            let mut acc = expr_return_flow(&first.body);
            for arm in iter {
                acc = combine_return_branches(acc, expr_return_flow(&arm.body));
            }
            acc
        }

        _ => {
            if expr_contains_bare_return(expr) {
                ReturnFlow::MayBareReturn
            } else {
                ReturnFlow::MayFallThrough
            }
        }
    }
}

fn classify_stmt_value_producer(
    eval: &Evaluator,
    stmt: &Stmt,
    caps: &HashMap<&str, &Value>,
    visited: &mut Vec<crate::model::RecursiveKey>,
) -> Option<bool> {
    match &stmt.kind {
        StmtKind::Expr(e) => classify_expr_value_producer(eval, e, caps, visited),
        _ => match stmt_return_flow(stmt) {
            ReturnFlow::AlwaysReturnsValue => Some(true),
            ReturnFlow::MayBareReturn | ReturnFlow::MayFallThrough => Some(false),
            ReturnFlow::AlwaysOtherExit => None,
        },
    }
}

fn classify_expr_value_producer(
    eval: &Evaluator,
    expr: &Expr,
    caps: &HashMap<&str, &Value>,
    visited: &mut Vec<crate::model::RecursiveKey>,
) -> Option<bool> {
    match expr_return_flow(expr) {
        ReturnFlow::AlwaysReturnsValue => return Some(true),
        ReturnFlow::MayBareReturn => return Some(false),
        ReturnFlow::MayFallThrough | ReturnFlow::AlwaysOtherExit => {}
    }
    match &expr.kind {
        ExprKind::DoBlock {
            tail: Some(tail), ..
        } => classify_expr_value_producer(eval, tail, caps, visited),
        ExprKind::DoBlock { tail: None, .. } => None,
        ExprKind::Return { .. } | ExprKind::Break { .. } | ExprKind::Continue { .. } => None,
        ExprKind::IfExpr {
            then_expr,
            else_expr,
            ..
        } => {
            let a = classify_expr_value_producer(eval, then_expr, caps, visited);
            let b = classify_expr_value_producer(eval, else_expr, caps, visited);
            match (a, b) {
                (Some(true), Some(true)) => Some(true),
                (Some(false), _) | (_, Some(false)) => Some(false),
                _ => None,
            }
        }

        ExprKind::MatchExpr { arms, .. } => {
            let mut all_true = true;
            for a in arms {
                match classify_expr_value_producer(eval, &a.body, caps, visited) {
                    Some(true) => {}
                    Some(false) => return Some(false),
                    None => all_true = false,
                }
            }
            if all_true {
                Some(true)
            } else {
                None
            }
        }

        ExprKind::Call { callee, .. } | ExprKind::Pipe { callee, .. } => {
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(v) = caps.get(name.as_str()) {
                    return classify_value_producer_inner(eval, v, visited);
                }
                if let Some(b) = eval.env.globals.get(name) {
                    return classify_value_producer_inner(eval, &b.value, visited);
                }
            }
            None
        }

        _ => Some(true),
    }
}

pub fn is_range_producer(eval: &Evaluator, v: &Value) -> bool {
    is_pure(eval, v) && is_value_producer(eval, v)
}

pub fn is_predicate(eval: &mut Evaluator, v: &Value) -> bool {
    if !is_range_producer(eval, v) {
        return false;
    }
    let Value::Computation(comp) = v else {
        return false;
    };
    let Some(comp_ps) = comp.try_param_space() else {
        return false;
    };
    let ps = Value::Shape(comp_ps);
    let Ok(range) = lambda_result_space(eval, comp, &ps, None) else {
        return false;
    };
    let bool_set = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
        Value::Bool(true),
        Value::Bool(false),
    ])));
    matches!(
        sets::try_subset(eval, &range, &bool_set, eval.config.proof_budget, None),
        Ok(Some(true))
    )
}

mod enumeration;
mod results;

pub(super) use enumeration::normal_belonging_over;
pub(super) use results::validate_recursive_dependent_result;
use results::{
    check_dependent_signature, dependent_result_bound, parameter_belonging,
    prove_parameter_predicate,
};

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::diag::{Span, Trap};
use crate::eval::{call, sets, Evaluator, Signal};
use crate::model::set::DerefSet;
use crate::model::{
    same, same_nature, ChirpInt, ComposedSet, Computation, DependentResult, EnumeratedSet,
    LabelSet, NativeId, Nature, RangeKind, RangeSet, Record, ResultConstraint, Shape, Signature,
    TupleShape, Value,
};
use crate::syntax::ast::{self, BinaryOp, CallArgs, Expr, ExprKind, Stmt, StmtKind, UnaryOp};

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
        ExprKind::Signature {
            params: sparams,
            result,
            ..
        } => {
            sparams.iter().all(|p| {
                p.constraint
                    .as_ref()
                    .is_none_or(|c| expr_is_pure(eval, c, caps, params, visited))
            }) && result
                .as_ref()
                .is_none_or(|r| r.dependent || expr_is_pure(eval, r, caps, params, visited))
        }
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

/// Conservative termination check (`_is_terminating`).
pub fn is_terminating(eval: &Evaluator, v: &Value) -> bool {
    let Value::Computation(comp) = v else {
        return false;
    };
    match comp.as_ref() {
        Computation::Native { id, .. } => id.is_terminating(),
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
        ExprKind::Signature {
            params: cparams,
            result,
            ..
        } => {
            cparams.iter().all(|p| {
                p.constraint
                    .as_ref()
                    .is_none_or(|c| expr_is_terminating(eval, c, caps, params))
            }) && result
                .as_ref()
                .is_none_or(|r| r.dependent || expr_is_terminating(eval, r, caps, params))
        }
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

fn extract_constraint_result_bound(c: &Value) -> Option<Value> {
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
        ExprKind::Signature { params, result, .. } => {
            params
                .iter()
                .any(|p| p.constraint.as_ref().is_some_and(expr_contains_bare_return))
                || result
                    .as_deref()
                    .is_some_and(|result| expr_contains_bare_return(&result.expr))
        }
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

/// Conservative value-range analysis for a computation over argument set `params`.
pub fn lambda_result_space(
    eval: &mut Evaluator,
    comp: &Computation,
    params: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    if params.is_empty_enumerated_set() {
        return Ok(params.clone());
    }
    if let Some(ResultConstraint::Dependent(dependent)) = comp.result_constraint() {
        return Ok(dependent_result_bound(eval, &dependent, params).unwrap_or(Value::UniversalSet));
    }
    match comp {
        Computation::Native { id, .. } => match id {
            NativeId::MathIntAdd => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Add, &self_c, &rhs_c))
            }
            NativeId::MathIntSub => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Sub, &self_c, &rhs_c))
            }
            NativeId::MathIntMul => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Mul, &self_c, &rhs_c))
            }
            NativeId::MathIntDiv => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Div, &self_c, &rhs_c))
            }
            NativeId::MathIntRem => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                let rhs_c = extract_field_constraint_from_set(params, "rhs")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_binary_arith_range(BinaryOp::Mod, &self_c, &rhs_c))
            }
            NativeId::MathIntNeg => {
                let self_c = extract_field_constraint_from_set(params, "self")
                    .unwrap_or(Value::Nature(Nature::Int));
                Ok(int_neg_range(&self_c))
            }
            _ => Ok(native_result_space(eval, *id)),
        },
        Computation::PredicateLambda { .. } => {
            Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                Value::Bool(true),
                Value::Bool(false),
            ]))))
        }
        Computation::RecursiveKnot { key, .. } => {
            let resolved = comp.try_target().ok_or_else(|| {
                eval.trap_error(
                    "cannot query `result_space` of unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            if let Some((_, assumed)) = eval
                .active_recursive_ranges
                .iter()
                .rev()
                .find(|(k, _)| crate::model::same::same_recursive_key(k, key))
            {
                return Ok(assumed.clone());
            }
            if let Some(dc) = comp.declared_constraint() {
                if let Some(bound) = extract_constraint_result_bound(&dc) {
                    return Ok(bound);
                }
            }
            // Single-step nature widening for unannotated recursive computations.
            let empty = Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()));
            eval.active_recursive_ranges.push((key.clone(), empty));
            let base_range = lambda_result_space(eval, &resolved, params, span)?;
            eval.active_recursive_ranges.pop();

            if let Ok(Value::EnumeratedSet(nats)) =
                sets::natures_in_set(eval, &base_range, eval.config.proof_budget, span)
            {
                if !nats.0.is_empty() {
                    let mut iter = nats.0.iter().cloned();
                    let mut candidate = iter.next().unwrap();
                    for next_nat in iter {
                        candidate =
                            Value::ComposedSet(Rc::new(ComposedSet::Union(candidate, next_nat)));
                    }
                    eval.active_recursive_ranges
                        .push((key.clone(), candidate.clone()));
                    let inductive_range = lambda_result_space(eval, &resolved, params, span)?;
                    eval.active_recursive_ranges.pop();
                    if matches!(
                        sets::try_subset(
                            eval,
                            &inductive_range,
                            &candidate,
                            eval.config.proof_budget,
                            span
                        )?,
                        Some(true)
                    ) {
                        return Ok(candidate);
                    }
                }
            }
            Ok(Value::UniversalSet)
        }
        Computation::UserLambda {
            param_space,
            captures,
            result_constraint,
            body,
            ..
        } => {
            let mut env_constraints: HashMap<String, Value> = HashMap::new();
            for (k, v) in captures {
                env_constraints.insert(
                    k.clone(),
                    Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v.clone()]))),
                );
            }
            for (pname, pconstraint) in &param_space.fields {
                let narrowed = extract_field_constraint_from_set(params, pname)
                    .unwrap_or_else(|| pconstraint.clone());
                env_constraints.insert(pname.clone(), narrowed);
            }
            let mut body_range = if stmt_always_diverges(body) {
                Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
            } else {
                stmt_range(eval, body, &mut env_constraints.clone(), 16)
            };
            let mut ret_ranges = Vec::new();
            collect_lambda_return_ranges(eval, body, &mut env_constraints, 16, &mut ret_ranges);
            for r in ret_ranges {
                body_range = union_ranges(body_range, r);
            }
            if let Some(ResultConstraint::Fixed(rc)) = result_constraint {
                if matches!(body_range, Value::UniversalSet) {
                    return Ok(rc.clone());
                }
                if matches!(
                    sets::try_subset(eval, &body_range, rc, eval.config.proof_budget, span),
                    Ok(Some(true))
                ) {
                    return Ok(body_range);
                }
                if matches!(
                    sets::try_subset(eval, rc, &body_range, eval.config.proof_budget, span),
                    Ok(Some(true))
                ) {
                    return Ok(rc.clone());
                }
                return Ok(Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                    body_range,
                    rc.clone(),
                ))));
            }
            Ok(body_range)
        }
    }
}

fn native_result_space(eval: &Evaluator, id: NativeId) -> Value {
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
        | NativeId::BuiltinSetBelongs
        | NativeId::IntrinsicCallableInvokePred => Value::Nature(Nature::Bool),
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
        NativeId::ComputeLambdaParamOrder
        | NativeId::NaturesConstructionOrder
        | NativeId::CallableDefaultParamOrder => Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(
            Value::Nature(Nature::LabelSet),
        ))),
        NativeId::EnumerationStart | NativeId::BuiltinCursorNext => {
            Value::Nature(Nature::EnumerationCursor)
        }
        NativeId::StrIndex => Value::Nature(Nature::Char),
        NativeId::StrSlice => Value::Nature(Nature::String),
        NativeId::NaturesNatureKind => Value::Nature(Nature::Enum(Nature::kind_enum())),
        NativeId::SetsDescribeRange => Value::Nature(Nature::Record),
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
        NativeId::IoInput => Value::Nature(Nature::String),
        NativeId::SystemRegister
        | NativeId::TraitsImplement
        | NativeId::TraitsSeal
        | NativeId::TraitsExclude
        | NativeId::ComputePromise
        | NativeId::ComputePanic
        | NativeId::IoPrint
        | NativeId::IoWrite
        | NativeId::TestingExpect
        | NativeId::TestingExpectStdout
        | NativeId::TestingExpectStderr
        | NativeId::TestingExpectExit
        | NativeId::TestingExpectTestFailure
        | NativeId::TestingInjectStdin => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
        _ => Value::UniversalSet,
    }
}

fn extract_field_constraint_from_set(params: &Value, field: &str) -> Option<Value> {
    match params {
        Value::Shape(sh) => sh.fields.get(field).cloned(),
        Value::EnumeratedSet(es) => {
            let mut vals = Vec::new();
            for item in &es.0 {
                match item {
                    Value::Record(r) => vals.push(r.0.get(field)?.clone()),
                    Value::StructValue(sv) => vals.push(sv.members.get(field)?.clone()),
                    _ => return None,
                }
            }
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                vals,
            ))))
        }
        _ => None,
    }
}

fn stmt_range(
    eval: &mut Evaluator,
    stmt: &Stmt,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    match &stmt.kind {
        StmtKind::Expr(e) => expr_range(eval, e, env, depth - 1),
        StmtKind::Let {
            name,
            constraint,
            init,
            ..
        } => {
            let c = if let Some(c_expr) = constraint {
                eval_static_const(eval, c_expr, env).unwrap_or(Value::UniversalSet)
            } else {
                expr_range(eval, init, env, depth - 1)
            };
            env.insert(name.clone(), c);
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        StmtKind::LetDestructure { items, .. } => {
            for item in items {
                let c = if let Some(c_expr) = &item.constraint {
                    eval_static_const(eval, c_expr, env).unwrap_or(Value::UniversalSet)
                } else {
                    Value::UniversalSet
                };
                env.insert(item.local.clone(), c);
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        StmtKind::Assign {
            target,
            path,
            op,
            value,
        } => {
            let v_range = if path.is_empty() && op.is_none() {
                expr_range(eval, value, env, depth - 1)
            } else {
                Value::UniversalSet
            };
            env.insert(target.clone(), v_range);
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        StmtKind::Block { entries, .. } => {
            let mut assigned = Vec::new();
            collect_assigned_vars_stmts(entries, &mut assigned);
            for var in assigned {
                if env.contains_key(&var) {
                    env.insert(var, Value::UniversalSet);
                }
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        StmtKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            let mut assigned = Vec::new();
            collect_assigned_vars_stmt(then_branch, &mut assigned);
            if let Some(el) = else_branch {
                collect_assigned_vars_stmt(el, &mut assigned);
            }
            for var in assigned {
                if env.contains_key(&var) {
                    env.insert(var, Value::UniversalSet);
                }
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
            let mut assigned = Vec::new();
            collect_assigned_vars_stmt(body, &mut assigned);
            for var in assigned {
                if env.contains_key(&var) {
                    env.insert(var, Value::UniversalSet);
                }
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        StmtKind::Match { arms, .. } => {
            let mut assigned = Vec::new();
            for a in arms {
                collect_assigned_vars_stmt(&a.body, &mut assigned);
            }
            for var in assigned {
                if env.contains_key(&var) {
                    env.insert(var, Value::UniversalSet);
                }
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        StmtKind::Impl { .. } => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
    }
}

fn collect_assigned_vars_stmts(stmts: &[Stmt], out: &mut Vec<String>) {
    for s in stmts {
        collect_assigned_vars_stmt(s, out);
    }
}

fn collect_assigned_vars_stmt(stmt: &Stmt, out: &mut Vec<String>) {
    match &stmt.kind {
        StmtKind::Assign { target, .. } => out.push(target.clone()),
        StmtKind::Block { entries, .. } => collect_assigned_vars_stmts(entries, out),
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
            collect_assigned_vars_stmt(body, out)
        }
        StmtKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_assigned_vars_stmt(then_branch, out);
            if let Some(el) = else_branch {
                collect_assigned_vars_stmt(el, out);
            }
        }
        StmtKind::Match { arms, .. } => {
            for a in arms {
                collect_assigned_vars_stmt(&a.body, out);
            }
        }
        StmtKind::Impl { .. } => {}
        _ => {}
    }
}

fn eval_static_const(eval: &Evaluator, expr: &Expr, env: &HashMap<String, Value>) -> Option<Value> {
    match &expr.kind {
        ExprKind::Ident(n) => match env.get(n) {
            Some(Value::EnumeratedSet(es)) if es.0.len() == 1 => Some(es.0[0].clone()),
            Some(_) => None,
            None => eval.env.globals.get(n).map(|b| b.value.clone()),
        },
        ExprKind::IntLit(digits) => ChirpInt::from_decimal_str(digits).ok().map(Value::Int),
        ExprKind::LabelSet(name) => Some(Value::LabelSet(Rc::new(LabelSet(name.clone())))),
        ExprKind::CharLit(c) => Some(Value::Char(crate::model::CodePoint::from_char(*c))),
        ExprKind::StringLit(s) => Some(Value::String(crate::model::ChirpString::from_str(s))),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => match eval_static_const(eval, inner, env)? {
            Value::Int(i) => Some(Value::Int(i.neg())),
            _ => None,
        },
        ExprKind::Unary {
            op: UnaryOp::Complement,
            expr: inner,
        } => {
            let s = eval_static_const(eval, inner, env)?;
            sets::is_set(eval, &s).then(|| Value::ComposedSet(Rc::new(ComposedSet::Complement(s))))
        }
        ExprKind::Unary {
            op: UnaryOp::DerefSet,
            expr: inner,
        } => {
            let s = eval_static_const(eval, inner, env)?;
            sets::is_set(eval, &s).then(|| Value::DerefSet(Rc::new(DerefSet(s))))
        }
        ExprKind::Unary {
            op: UnaryOp::CmpEq,
            expr: inner,
        } => {
            let v = eval_static_const(eval, inner, env)?;
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v]))))
        }
        ExprKind::Unary {
            op: UnaryOp::CmpNe,
            expr: inner,
        } => {
            let v = eval_static_const(eval, inner, env)?;
            let single = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])));
            Some(Value::ComposedSet(Rc::new(ComposedSet::Complement(single))))
        }
        ExprKind::Unary {
            op: op @ (UnaryOp::CmpLt | UnaryOp::CmpLe | UnaryOp::CmpGt | UnaryOp::CmpGe),
            expr: inner,
        } => {
            let v = eval_static_const(eval, inner, env)?;
            if !sets::is_orderable_nature(eval, &v.nature()) {
                return None;
            }
            let rs = match op {
                UnaryOp::CmpLt => RangeSet::below(v, false),
                UnaryOp::CmpLe => RangeSet::below(v, true),
                UnaryOp::CmpGt => RangeSet::above(v, false),
                UnaryOp::CmpGe => RangeSet::above(v, true),
                _ => unreachable!(),
            };
            Some(Value::RangeSet(Rc::new(rs)))
        }
        ExprKind::Binary {
            op: op @ (BinaryOp::Eq | BinaryOp::Ne),
            left,
            right,
        } => {
            let left = eval_static_const(eval, left, env)?;
            let right = eval_static_const(eval, right, env)?;
            Some(Value::Bool(same(&left, &right) == (*op == BinaryOp::Eq)))
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let Value::Bool(condition) = eval_static_const(eval, cond, env)? else {
                return None;
            };
            eval_static_const(eval, if condition { then_expr } else { else_expr }, env)
        }
        ExprKind::DoBlock {
            label: None,
            constraint: None,
            entries,
            tail: Some(tail),
        } if entries.is_empty() => eval_static_const(eval, tail, env),
        ExprKind::Binary {
            op: BinaryOp::RangeHalf | BinaryOp::RangeClosed,
            left,
            right,
        } => {
            let l = eval_static_const(eval, left, env)?;
            let r = eval_static_const(eval, right, env)?;
            if same_nature(&l.nature(), &r.nature()) && sets::is_orderable_nature(eval, &l.nature())
            {
                let kind = if matches!(
                    expr.kind,
                    ExprKind::Binary {
                        op: BinaryOp::RangeClosed,
                        ..
                    }
                ) {
                    RangeKind::Closed
                } else {
                    RangeKind::HalfOpen
                };
                Some(Value::RangeSet(Rc::new(RangeSet::two_bounded(l, r, kind))))
            } else {
                None
            }
        }
        ExprKind::Binary {
            op: op @ (BinaryOp::Union | BinaryOp::Intersect | BinaryOp::Diff),
            left,
            right,
        } => {
            let l = eval_static_const(eval, left, env)?;
            let r = eval_static_const(eval, right, env)?;
            if !sets::is_set(eval, &l) || !sets::is_set(eval, &r) {
                return None;
            }
            Some(match op {
                BinaryOp::Union => Value::ComposedSet(Rc::new(ComposedSet::Union(l, r))),
                BinaryOp::Intersect => Value::ComposedSet(Rc::new(ComposedSet::Intersection(l, r))),
                BinaryOp::Diff => {
                    let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(r)));
                    Value::ComposedSet(Rc::new(ComposedSet::Intersection(l, comp)))
                }
                _ => unreachable!(),
            })
        }
        ExprKind::EnumeratedSet(items) => {
            let mut vals = Vec::with_capacity(items.len());
            for item in items {
                vals.push(eval_static_const(eval, item, env)?);
            }
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                vals,
            ))))
        }
        _ => None,
    }
}

fn expr_range(
    eval: &mut Evaluator,
    expr: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    match &expr.kind {
        ExprKind::IntLit(digits) => ChirpInt::from_decimal_str(digits)
            .map(|n| Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Int(n)]))))
            .unwrap_or(Value::Nature(Nature::Int)),
        ExprKind::LabelSet(name) => {
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::LabelSet(Rc::new(
                LabelSet(name.clone()),
            ))])))
        }
        ExprKind::CharLit(c) => Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Char(
            crate::model::CodePoint::from_char(*c),
        )]))),
        ExprKind::StringLit(s) => {
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::String(
                crate::model::ChirpString::from_str(s),
            )])))
        }
        ExprKind::Ident(name) => {
            env.get(name)
                .cloned()
                .or_else(|| {
                    eval.env.globals.get(name).map(|b| {
                        Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![b.value.clone()])))
                    })
                })
                .unwrap_or(Value::UniversalSet)
        }
        ExprKind::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => unary_neg_expr_range(eval, inner, env, depth - 1),
            UnaryOp::Not => Value::Nature(Nature::Bool),
            UnaryOp::Complement => Value::Nature(Nature::ComposedSet),
            UnaryOp::DerefSet => {
                if let Some(ds_val) = eval_static_const(eval, expr, env) {
                    return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![ds_val])));
                }
                Value::Nature(Nature::DerefSet)
            }
            UnaryOp::Deref => deref_expr_range(eval, inner, env, depth - 1),
            UnaryOp::CmpEq => {
                if let Value::EnumeratedSet(es) = expr_range(eval, inner, env, depth - 1) {
                    if es.0.len() == 1 {
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![es.0[0].clone()]))),
                        ])));
                    }
                }
                Value::Nature(Nature::EnumeratedSet)
            }
            UnaryOp::CmpNe => {
                if let Value::EnumeratedSet(es) = expr_range(eval, inner, env, depth - 1) {
                    if es.0.len() == 1 {
                        let single =
                            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![es.0[0].clone()])));
                        let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(single)));
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![comp])));
                    }
                }
                Value::Nature(Nature::ComposedSet)
            }
            UnaryOp::CmpLt | UnaryOp::CmpLe | UnaryOp::CmpGt | UnaryOp::CmpGe => {
                if let Some(rs_val) = eval_static_const(eval, expr, env) {
                    return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![rs_val])));
                }
                Value::Nature(Nature::RangeSet)
            }
        },
        ExprKind::Binary { op, left, right } => match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                binary_arith_expr_range(eval, *op, left, right, env, depth - 1)
            }
            BinaryOp::In | BinaryOp::NotIn => {
                belonging_expr_range(eval, *op == BinaryOp::In, left, right, env, depth - 1)
            }
            BinaryOp::Or
            | BinaryOp::And
            | BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge => Value::Nature(Nature::Bool),
            BinaryOp::Union | BinaryOp::Diff | BinaryOp::Intersect => {
                Value::Nature(Nature::ComposedSet)
            }
            BinaryOp::RangeHalf | BinaryOp::RangeClosed => Value::Nature(Nature::RangeSet),
        },
        ExprKind::EnumeratedSet(items) => {
            if items.is_empty() {
                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::EnumeratedSet(
                    Rc::new(EnumeratedSet::empty()),
                )])));
            }
            let mut singletons = Vec::new();
            for item in items {
                if let Value::EnumeratedSet(es) = expr_range(eval, item, env, depth - 1) {
                    if es.0.len() == 1 {
                        singletons.push(es.0[0].clone());
                        continue;
                    }
                }
                return Value::Nature(Nature::EnumeratedSet);
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::EnumeratedSet(Rc::new(
                EnumeratedSet::from_values(singletons),
            ))])))
        }
        ExprKind::RecordLit(_) | ExprKind::RecordUpdate { .. } => Value::Nature(Nature::Record),
        ExprKind::TupleLit(items) => {
            let mut ranges = Vec::with_capacity(items.len());
            for item in items {
                let r = expr_range(eval, item, env, depth - 1);
                if r.is_empty_enumerated_set() {
                    return r;
                }
                ranges.push(r);
            }
            Value::TupleShape(Rc::new(TupleShape(ranges)))
        }
        ExprKind::PredicateSet { .. } => Value::Nature(Nature::PredicateSet),
        ExprKind::ShapeExpr { .. } => Value::Nature(Nature::Shape),
        ExprKind::TupleShapeExpr(_) => Value::Nature(Nature::TupleShape),
        ExprKind::StructDef { .. } | ExprKind::EnumDef { .. } => Value::Nature(Nature::Nature),
        ExprKind::TraitDef(_) => Value::Nature(Nature::Trait),
        ExprKind::Mutual(_) => Value::Nature(Nature::Record),
        ExprKind::Lambda { .. } => Value::Nature(Nature::Computation),
        ExprKind::Signature { .. } => Value::Nature(Nature::Signature),
        ExprKind::DoBlock {
            label,
            constraint,
            entries,
            tail,
        } => {
            let mut inner_env = env.clone();
            let mut unreachable = false;
            for s in entries {
                if unreachable {
                    break;
                }
                let _ = stmt_range(eval, s, &mut inner_env, depth - 1);
                if stmt_always_diverges(s) {
                    unreachable = true;
                    break;
                }
                refine_after_conditional_jump(eval, s, &mut inner_env);
            }
            let mut exits = if !unreachable {
                tail.as_ref()
                    .map(|t| expr_range(eval, t, &mut inner_env, depth - 1))
            } else {
                None
            };
            if let Some(lbl) = label {
                let mut break_ranges = Vec::new();
                collect_do_break_ranges(
                    eval,
                    entries,
                    tail.as_deref(),
                    lbl,
                    &mut env.clone(),
                    depth - 1,
                    &mut break_ranges,
                );
                for br in break_ranges {
                    exits = Some(match exits {
                        None => br,
                        Some(prev) => union_ranges(prev, br),
                    });
                }
            }
            let exits_union =
                exits.unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())));
            if let Some(rc_expr) = constraint {
                if let Some(rc) = eval_static_const(eval, rc_expr, env) {
                    if matches!(exits_union, Value::UniversalSet) {
                        return rc;
                    }
                    if matches!(
                        sets::try_subset(eval, &exits_union, &rc, eval.config.proof_budget, None),
                        Ok(Some(true))
                    ) {
                        return exits_union;
                    }
                    if matches!(
                        sets::try_subset(eval, &rc, &exits_union, eval.config.proof_budget, None),
                        Ok(Some(true))
                    ) {
                        return rc;
                    }
                    return Value::ComposedSet(Rc::new(ComposedSet::Intersection(exits_union, rc)));
                }
            }
            exits_union
        }
        ExprKind::Return { .. } | ExprKind::Break { .. } | ExprKind::Continue { .. } => {
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let mut then_env = env.clone();
            let mut else_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            refine_condition(eval, cond, false, &mut else_env);
            let a = expr_range(eval, then_expr, &mut then_env, depth - 1);
            let b = expr_range(eval, else_expr, &mut else_env, depth - 1);
            union_ranges(a, b)
        }
        ExprKind::MatchExpr { subject, arms } => {
            let subject_var = if let ExprKind::Ident(v) = &subject.kind {
                Some(v.clone())
            } else {
                None
            };
            let mut acc: Option<Value> = None;
            let mut rem_env = env.clone();
            for a in arms {
                let mut arm_env = rem_env.clone();
                if let Some(var) = &subject_var {
                    if let Some(sel_val) = eval_static_const(eval, &a.selector, &rem_env) {
                        if sets::is_set(eval, &sel_val)
                            && !constraint_depends_on_open_trait(eval, &sel_val)
                        {
                            refine_var(&mut arm_env, var, sel_val.clone());
                            let comp =
                                Value::ComposedSet(Rc::new(ComposedSet::Complement(sel_val)));
                            refine_var(&mut rem_env, var, comp);
                        }
                    }
                }
                let r = expr_range(eval, &a.body, &mut arm_env, depth - 1);
                acc = Some(match acc {
                    None => r,
                    Some(prev) => union_ranges(prev, r),
                });
            }
            acc.unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())))
        }
        ExprKind::Call { callee, .. } | ExprKind::Pipe { callee, .. } => {
            if let ExprKind::Ident(_) = &callee.kind {
                if let Some(callee_val) = eval_static_const(eval, callee, env) {
                    match &callee_val {
                        Value::Computation(c) => {
                            if let Ok(r) = lambda_result_space(eval, c, &Value::UniversalSet, None)
                            {
                                return r;
                            }
                        }
                        Value::Nature(n) => return Value::Nature(n.clone()),
                        _ => {}
                    }
                }
            }
            Value::UniversalSet
        }
        ExprKind::Member { object, field } => {
            let obj_r = expr_range(eval, object, env, depth - 1);
            if let Value::EnumeratedSet(es) = &obj_r {
                if es.0.len() == 1 {
                    match &es.0[0] {
                        Value::Record(r) => {
                            if let Some(fv) = r.0.get(field) {
                                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                    fv.clone()
                                ])));
                            }
                        }
                        Value::StructValue(sv) => {
                            if let Some(fv) = sv.members.get(field) {
                                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                    fv.clone()
                                ])));
                            }
                        }
                        Value::Trait(tr) => {
                            return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                Value::TraitDispatcher(tr.clone(), Rc::from(field.as_str())),
                            ])));
                        }
                        Value::Nature(Nature::Struct(sd)) => {
                            if let Some(sh) = sd.try_shape() {
                                if let Some(fc) = sh.fields.get(field) {
                                    return fc.clone();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            if let Value::Nature(Nature::Struct(sd)) = &obj_r {
                if let Some(sh) = sd.try_shape() {
                    if let Some(fc) = sh.fields.get(field) {
                        return fc.clone();
                    }
                }
            }
            if matches!(obj_r, Value::Nature(Nature::Trait)) {
                return Value::Nature(Nature::TraitDispatcher);
            }
            if let Value::Shape(sh) = &obj_r {
                if let Some(fc) = sh.fields.get(field) {
                    return fc.clone();
                }
            }
            Value::UniversalSet
        }
        ExprKind::Index { object, index } => index_expr_range(eval, object, index, env, depth - 1),
    }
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
    Value::ComposedSet(Rc::new(crate::model::ComposedSet::Union(a, b)))
}

#[derive(Clone, Debug)]
enum IntBounds {
    Empty,
    Interval {
        lo: Option<ChirpInt>,
        hi: Option<ChirpInt>,
    },
    NotInt,
}

fn extract_int_bounds(set: &Value) -> IntBounds {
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

fn bounds_to_int_set(lo: Option<ChirpInt>, hi: Option<ChirpInt>) -> Value {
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

fn belonging_expr_range(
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

fn int_neg_range(self_c: &Value) -> Value {
    match extract_int_bounds(self_c) {
        IntBounds::Empty => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
        IntBounds::Interval { lo, hi } => {
            bounds_to_int_set(hi.map(|u| u.neg()), lo.map(|l| l.neg()))
        }
        _ => Value::Nature(Nature::Int),
    }
}

fn int_binary_arith_range(op: BinaryOp, self_c: &Value, rhs_c: &Value) -> Value {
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

fn unary_neg_expr_range(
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

fn binary_arith_expr_range(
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlTargetKind {
    Loop,
    DoBlock,
}

struct ControlTarget {
    name: Option<String>,
    kind: ControlTargetKind,
}

struct ControlFlowValidator {
    in_boot_mode: bool,
    in_lambda: bool,
    lambda_has_result_constraint: bool,
    targets: Vec<ControlTarget>,
}

impl ControlFlowValidator {
    fn validate_module(&mut self, module: &ast::Module) -> Result<(), Trap> {
        for s in &module.entries {
            self.validate_stmt(s)?;
        }
        Ok(())
    }

    fn check_label_reserved(&self, label: &Option<String>, span: Span) -> Result<(), Trap> {
        if let Some(lbl) = label {
            if lbl.starts_with('_') && !self.in_boot_mode {
                return Err(Trap::error(
                    format!("cannot define reserved label `#{lbl}` outside bootstrap"),
                    Some(span),
                ));
            }
        }
        Ok(())
    }

    fn validate_stmt(&mut self, stmt: &Stmt) -> Result<(), Trap> {
        match &stmt.kind {
            StmtKind::Let {
                constraint, init, ..
            } => {
                if let Some(c) = constraint {
                    self.validate_expr(c)?;
                }
                self.validate_expr(init)
            }
            StmtKind::LetDestructure { items, init, .. } => {
                for item in items {
                    if let Some(c) = &item.constraint {
                        self.validate_expr(c)?;
                    }
                }
                self.validate_expr(init)
            }
            StmtKind::Assign { path, value, .. } => {
                for seg in path {
                    if let ast::PathSegment::Index(idx) = seg {
                        self.validate_expr(idx)?;
                    }
                }
                self.validate_expr(value)
            }
            StmtKind::Expr(e) => self.validate_expr(e),
            StmtKind::Block { label, entries } => {
                self.check_label_reserved(label, stmt.span)?;
                let pushed = if let Some(l) = label {
                    self.targets.push(ControlTarget {
                        name: Some(l.clone()),
                        kind: ControlTargetKind::DoBlock,
                    });
                    true
                } else {
                    false
                };
                for s in entries {
                    if let Err(e) = self.validate_stmt(s) {
                        if pushed {
                            self.targets.pop();
                        }
                        return Err(e);
                    }
                }
                if pushed {
                    self.targets.pop();
                }
                Ok(())
            }
            StmtKind::While { label, cond, body } => {
                self.check_label_reserved(label, stmt.span)?;
                self.validate_expr(cond)?;
                self.targets.push(ControlTarget {
                    name: label.clone(),
                    kind: ControlTargetKind::Loop,
                });
                let res = self.validate_stmt(body);
                self.targets.pop();
                res
            }
            StmtKind::For {
                label,
                source,
                body,
                ..
            } => {
                self.check_label_reserved(label, stmt.span)?;
                self.validate_expr(source)?;
                self.targets.push(ControlTarget {
                    name: label.clone(),
                    kind: ControlTargetKind::Loop,
                });
                let res = self.validate_stmt(body);
                self.targets.pop();
                res
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.validate_expr(cond)?;
                self.validate_stmt(then_branch)?;
                if let Some(el) = else_branch {
                    self.validate_stmt(el)?;
                }
                Ok(())
            }
            StmtKind::Match { subject, arms } => {
                self.validate_expr(subject)?;
                for arm in arms {
                    self.validate_expr(&arm.selector)?;
                    self.validate_stmt(&arm.body)?;
                }
                Ok(())
            }
            StmtKind::Impl(imp) => {
                self.validate_expr(&imp.trait_expr)?;
                self.validate_expr(&imp.target_expr)?;
                for e in &imp.entries {
                    self.validate_expr(&e.value)?;
                }
                Ok(())
            }
        }
    }

    fn validate_predicate(&mut self, pred: &ast::PredicateClause) -> Result<(), Trap> {
        let saved_in_lambda = self.in_lambda;
        let saved_has_rc = self.lambda_has_result_constraint;
        let saved_targets = std::mem::take(&mut self.targets);
        self.in_lambda = false;
        self.lambda_has_result_constraint = false;
        let res = self.validate_expr(&pred.expr);
        self.in_lambda = saved_in_lambda;
        self.lambda_has_result_constraint = saved_has_rc;
        self.targets = saved_targets;
        res
    }

    fn validate_result_clause(&mut self, result: &ast::ResultClause) -> Result<(), Trap> {
        if !result.dependent {
            return self.validate_expr(&result.expr);
        }
        let saved_in_lambda = self.in_lambda;
        let saved_has_result = self.lambda_has_result_constraint;
        let saved_targets = std::mem::take(&mut self.targets);
        self.in_lambda = true;
        self.lambda_has_result_constraint = false;
        let checked = self.validate_expr(&result.expr);
        self.in_lambda = saved_in_lambda;
        self.lambda_has_result_constraint = saved_has_result;
        self.targets = saved_targets;
        checked
    }

    fn validate_expr(&mut self, expr: &Expr) -> Result<(), Trap> {
        match &expr.kind {
            ExprKind::Ident(_)
            | ExprKind::LabelSet(_)
            | ExprKind::IntLit(_)
            | ExprKind::CharLit(_)
            | ExprKind::StringLit(_)
            | ExprKind::EnumDef { .. } => Ok(()),
            ExprKind::Unary { expr: inner, .. } => self.validate_expr(inner),
            ExprKind::Binary { left, right, .. } => {
                self.validate_expr(left)?;
                self.validate_expr(right)
            }
            ExprKind::Member { object, .. } => self.validate_expr(object),
            ExprKind::Index { object, index } => {
                self.validate_expr(object)?;
                self.validate_expr(index)
            }
            ExprKind::Call { callee, args } => {
                self.validate_expr(callee)?;
                match args {
                    CallArgs::Empty => Ok(()),
                    CallArgs::Named(fs) => {
                        for f in fs {
                            self.validate_expr(&f.value)?;
                        }
                        Ok(())
                    }
                    CallArgs::Positional { unnamed, named } => {
                        for arg in unnamed {
                            self.validate_expr(arg)?;
                        }
                        for f in named {
                            self.validate_expr(&f.value)?;
                        }
                        Ok(())
                    }
                    CallArgs::Spread { base, overrides } => {
                        self.validate_expr(base)?;
                        for f in overrides {
                            self.validate_expr(&f.value)?;
                        }
                        Ok(())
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
                self.validate_expr(lhs)?;
                self.validate_expr(callee)?;
                for arg in unnamed {
                    self.validate_expr(arg)?;
                }
                for f in named {
                    self.validate_expr(&f.value)?;
                }
                Ok(())
            }
            ExprKind::EnumeratedSet(items)
            | ExprKind::TupleLit(items)
            | ExprKind::TupleShapeExpr(items) => {
                for item in items {
                    self.validate_expr(item)?;
                }
                Ok(())
            }
            ExprKind::RecordLit(fs) => {
                for f in fs {
                    self.validate_expr(&f.value)?;
                }
                Ok(())
            }
            ExprKind::RecordUpdate { base, overrides } => {
                self.validate_expr(base)?;
                for f in overrides {
                    self.validate_expr(&f.value)?;
                }
                Ok(())
            }
            ExprKind::PredicateSet {
                domain, predicate, ..
            } => {
                if let Some(d) = domain {
                    self.validate_expr(d)?;
                }
                self.validate_predicate(predicate)
            }
            ExprKind::StructDef {
                slots, predicate, ..
            } => {
                for s in slots {
                    self.validate_expr(&s.constraint)?;
                    if let Some(d) = &s.default {
                        self.validate_expr(d)?;
                    }
                }
                if let Some(p) = predicate {
                    self.validate_predicate(p)?;
                }
                Ok(())
            }
            ExprKind::TraitDef(td) => {
                for s in &td.slots {
                    self.validate_expr(&s.constraint)?;
                    if let Some(d) = &s.default {
                        self.validate_expr(d)?;
                    }
                }
                if let Some(p) = &td.predicate {
                    self.validate_predicate(p)?;
                }
                Ok(())
            }
            ExprKind::ShapeExpr { fields, predicate } => {
                for f in fields {
                    self.validate_expr(&f.constraint)?;
                }
                if let Some(p) = predicate {
                    self.validate_predicate(p)?;
                }
                Ok(())
            }
            ExprKind::Mutual(m) => {
                for e in &m.entries {
                    if let Some(c) = &e.constraint {
                        self.validate_expr(c)?;
                    }
                    self.validate_expr(&e.value)?;
                }
                Ok(())
            }
            ExprKind::Lambda {
                params,
                param_predicate,
                result_constraint,
                body,
                ..
            } => {
                for p in params {
                    if let Some(c) = &p.constraint {
                        self.validate_expr(c)?;
                    }
                    if let Some(d) = &p.default {
                        self.validate_expr(d)?;
                    }
                }
                if let Some(pp) = param_predicate {
                    self.validate_predicate(pp)?;
                }
                if let Some(rc) = result_constraint {
                    self.validate_result_clause(rc)?;
                }
                let saved_in_lambda = self.in_lambda;
                let saved_has_rc = self.lambda_has_result_constraint;
                let saved_targets = std::mem::take(&mut self.targets);
                self.in_lambda = true;
                self.lambda_has_result_constraint = result_constraint.is_some();
                let res = self.validate_stmt(body);
                self.in_lambda = saved_in_lambda;
                self.lambda_has_result_constraint = saved_has_rc;
                self.targets = saved_targets;
                res
            }
            ExprKind::Signature {
                params,
                param_predicate,
                result,
            } => {
                for p in params {
                    if let Some(c) = &p.constraint {
                        self.validate_expr(c)?;
                    }
                }
                if let Some(pp) = param_predicate {
                    self.validate_predicate(pp)?;
                }
                if let Some(r) = result {
                    self.validate_result_clause(r)?;
                }
                Ok(())
            }
            ExprKind::DoBlock {
                label,
                constraint,
                entries,
                tail,
            } => {
                self.check_label_reserved(label, expr.span)?;
                if let Some(c) = constraint {
                    self.validate_expr(c)?;
                }
                let pushed = if let Some(l) = label {
                    self.targets.push(ControlTarget {
                        name: Some(l.clone()),
                        kind: ControlTargetKind::DoBlock,
                    });
                    true
                } else {
                    false
                };
                for s in entries {
                    if let Err(e) = self.validate_stmt(s) {
                        if pushed {
                            self.targets.pop();
                        }
                        return Err(e);
                    }
                }
                let res = if let Some(t) = tail {
                    self.validate_expr(t)
                } else {
                    Ok(())
                };
                if pushed {
                    self.targets.pop();
                }
                res
            }
            ExprKind::Return { value } => {
                if !self.in_lambda {
                    return Err(Trap::error("`return` used outside lambda", Some(expr.span)));
                }
                if value.is_none() && self.lambda_has_result_constraint {
                    return Err(Trap::error(
                        "bare `return` is not allowed in a result-constrained lambda",
                        Some(expr.span),
                    ));
                }
                if let Some(v) = value {
                    self.validate_expr(v)?;
                }
                Ok(())
            }
            ExprKind::Break { label, value } => {
                match label {
                    None => {
                        if !self
                            .targets
                            .iter()
                            .rev()
                            .any(|t| t.kind == ControlTargetKind::Loop)
                        {
                            return Err(Trap::error("`break` used outside loop", Some(expr.span)));
                        }
                    }
                    Some(l) => {
                        let Some(target) = self
                            .targets
                            .iter()
                            .rev()
                            .find(|t| t.name.as_deref() == Some(l.as_str()))
                        else {
                            return Err(Trap::error(
                                format!("undefined label `#{l}` in `break`"),
                                Some(expr.span),
                            ));
                        };
                        if target.kind == ControlTargetKind::Loop && value.is_some() {
                            return Err(Trap::error(
                                format!("cannot `break #{l}` with a value from a loop"),
                                Some(expr.span),
                            ));
                        }
                    }
                }
                if let Some(v) = value {
                    self.validate_expr(v)?;
                }
                Ok(())
            }
            ExprKind::Continue { label } => {
                match label {
                    None => {
                        if !self
                            .targets
                            .iter()
                            .rev()
                            .any(|t| t.kind == ControlTargetKind::Loop)
                        {
                            return Err(Trap::error(
                                "`continue` used outside loop",
                                Some(expr.span),
                            ));
                        }
                    }
                    Some(l) => {
                        let Some(target) = self
                            .targets
                            .iter()
                            .rev()
                            .find(|t| t.name.as_deref() == Some(l.as_str()))
                        else {
                            return Err(Trap::error(
                                format!("undefined label `#{l}` in `continue`"),
                                Some(expr.span),
                            ));
                        };
                        if target.kind == ControlTargetKind::DoBlock {
                            return Err(Trap::error(
                                format!("cannot `continue #{l}` targeting a `do` block"),
                                Some(expr.span),
                            ));
                        }
                    }
                }
                Ok(())
            }
            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                self.validate_expr(cond)?;
                self.validate_expr(then_expr)?;
                self.validate_expr(else_expr)
            }
            ExprKind::MatchExpr { subject, arms } => {
                self.validate_expr(subject)?;
                for arm in arms {
                    self.validate_expr(&arm.selector)?;
                    self.validate_expr(&arm.body)?;
                }
                Ok(())
            }
        }
    }
}

pub fn validate_module_control_flow(module: &ast::Module, in_boot_mode: bool) -> Result<(), Trap> {
    let mut v = ControlFlowValidator {
        in_boot_mode,
        in_lambda: false,
        lambda_has_result_constraint: false,
        targets: Vec::new(),
    };
    v.validate_module(module)
}

pub(crate) fn stmt_always_diverges(stmt: &Stmt) -> bool {
    match &stmt.kind {
        StmtKind::Expr(e) => expr_always_diverges(e),
        StmtKind::Block { entries, .. } => entries.iter().any(stmt_always_diverges),
        StmtKind::If {
            then_branch,
            else_branch: Some(el),
            ..
        } => stmt_always_diverges(then_branch) && stmt_always_diverges(el),
        StmtKind::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|a| stmt_always_diverges(&a.body))
        }
        _ => false,
    }
}

fn expr_always_diverges(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Return { .. } | ExprKind::Break { .. } | ExprKind::Continue { .. } => true,
        ExprKind::DoBlock { entries, tail, .. } => {
            entries.iter().any(stmt_always_diverges)
                || tail.as_ref().is_some_and(|t| expr_always_diverges(t))
        }
        ExprKind::IfExpr {
            then_expr,
            else_expr,
            ..
        } => expr_always_diverges(then_expr) && expr_always_diverges(else_expr),
        ExprKind::MatchExpr { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|a| expr_always_diverges(&a.body))
        }
        _ => false,
    }
}

fn refine_after_conditional_jump(
    eval: &mut Evaluator,
    stmt: &Stmt,
    env: &mut HashMap<String, Value>,
) {
    if let StmtKind::If {
        cond,
        then_branch,
        else_branch,
    } = &stmt.kind
    {
        let then_div = stmt_always_diverges(then_branch);
        let else_div = else_branch
            .as_ref()
            .is_some_and(|e| stmt_always_diverges(e));
        if then_div && !else_div {
            refine_condition(eval, cond, false, env);
        } else if !then_div && else_div {
            refine_condition(eval, cond, true, env);
        }
    }
}

fn collect_lambda_return_ranges(
    eval: &mut Evaluator,
    stmt: &Stmt,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    match &stmt.kind {
        StmtKind::Let { .. } | StmtKind::LetDestructure { .. } | StmtKind::Assign { .. } => {
            let _ = stmt_range(eval, stmt, env, depth);
        }
        StmtKind::Expr(e) => collect_expr_return_ranges(eval, e, env, depth, out),
        StmtKind::Block { entries, .. } => {
            let mut inner_env = env.clone();
            for s in entries {
                collect_lambda_return_ranges(eval, s, &mut inner_env, depth - 1, out);
                if stmt_always_diverges(s) {
                    break;
                }
                refine_after_conditional_jump(eval, s, &mut inner_env);
            }
        }
        StmtKind::While { cond, body, .. } => {
            let mut body_env = env.clone();
            refine_condition(eval, cond, true, &mut body_env);
            collect_lambda_return_ranges(eval, body, &mut body_env, depth - 1, out);
        }
        StmtKind::For { body, .. } => {
            let mut body_env = env.clone();
            collect_lambda_return_ranges(eval, body, &mut body_env, depth - 1, out);
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let mut then_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            collect_lambda_return_ranges(eval, then_branch, &mut then_env, depth - 1, out);
            if let Some(el) = else_branch {
                let mut else_env = env.clone();
                refine_condition(eval, cond, false, &mut else_env);
                collect_lambda_return_ranges(eval, el, &mut else_env, depth - 1, out);
            }
        }
        StmtKind::Match { arms, .. } => {
            for arm in arms {
                let mut arm_env = env.clone();
                collect_lambda_return_ranges(eval, &arm.body, &mut arm_env, depth - 1, out);
            }
        }
        StmtKind::Impl { .. } => {}
    }
}

fn collect_expr_return_ranges(
    eval: &mut Evaluator,
    expr: &Expr,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    match &expr.kind {
        ExprKind::Return { value: Some(v) } => {
            collect_expr_return_ranges(eval, v, env, depth - 1, out);
            out.push(expr_range(eval, v, env, depth - 1));
        }
        ExprKind::Return { value: None } => {}
        ExprKind::Break { value: Some(v), .. } => {
            collect_expr_return_ranges(eval, v, env, depth - 1, out);
        }
        ExprKind::DoBlock { entries, tail, .. } => {
            let mut inner_env = env.clone();
            for s in entries {
                collect_lambda_return_ranges(eval, s, &mut inner_env, depth - 1, out);
                if stmt_always_diverges(s) {
                    return;
                }
                refine_after_conditional_jump(eval, s, &mut inner_env);
            }
            if let Some(t) = tail {
                collect_expr_return_ranges(eval, t, &mut inner_env, depth - 1, out);
            }
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let mut then_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            collect_expr_return_ranges(eval, then_expr, &mut then_env, depth - 1, out);
            let mut else_env = env.clone();
            refine_condition(eval, cond, false, &mut else_env);
            collect_expr_return_ranges(eval, else_expr, &mut else_env, depth - 1, out);
        }
        ExprKind::MatchExpr { arms, .. } => {
            for arm in arms {
                let mut arm_env = env.clone();
                collect_expr_return_ranges(eval, &arm.body, &mut arm_env, depth - 1, out);
            }
        }
        _ => {}
    }
}

fn collect_do_break_ranges(
    eval: &mut Evaluator,
    entries: &[Stmt],
    tail: Option<&Expr>,
    label: &str,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    for s in entries {
        collect_stmt_break_ranges(eval, s, label, env, depth, out);
        if stmt_always_diverges(s) {
            return;
        }
        refine_after_conditional_jump(eval, s, env);
    }
    if let Some(t) = tail {
        collect_expr_break_ranges(eval, t, label, env, depth, out);
    }
}

fn collect_stmt_break_ranges(
    eval: &mut Evaluator,
    stmt: &Stmt,
    label: &str,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    match &stmt.kind {
        StmtKind::Let { .. } | StmtKind::LetDestructure { .. } | StmtKind::Assign { .. } => {
            let _ = stmt_range(eval, stmt, env, depth);
        }
        StmtKind::Expr(e) => collect_expr_break_ranges(eval, e, label, env, depth - 1, out),
        StmtKind::Block {
            label: inner_lbl,
            entries,
        } => {
            if inner_lbl.as_deref() == Some(label) {
                return;
            }
            let mut inner_env = env.clone();
            collect_do_break_ranges(eval, entries, None, label, &mut inner_env, depth - 1, out);
        }
        StmtKind::While {
            label: inner_lbl,
            cond,
            body,
        } => {
            if inner_lbl.as_deref() == Some(label) {
                return;
            }
            let mut body_env = env.clone();
            refine_condition(eval, cond, true, &mut body_env);
            collect_stmt_break_ranges(eval, body, label, &mut body_env, depth - 1, out);
        }
        StmtKind::For {
            label: inner_lbl,
            body,
            ..
        } => {
            if inner_lbl.as_deref() == Some(label) {
                return;
            }
            let mut body_env = env.clone();
            collect_stmt_break_ranges(eval, body, label, &mut body_env, depth - 1, out);
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let mut then_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            collect_stmt_break_ranges(eval, then_branch, label, &mut then_env, depth - 1, out);
            if let Some(el) = else_branch {
                let mut else_env = env.clone();
                refine_condition(eval, cond, false, &mut else_env);
                collect_stmt_break_ranges(eval, el, label, &mut else_env, depth - 1, out);
            }
        }
        StmtKind::Match { arms, .. } => {
            for arm in arms {
                let mut arm_env = env.clone();
                collect_stmt_break_ranges(eval, &arm.body, label, &mut arm_env, depth - 1, out);
            }
        }
        StmtKind::Impl { .. } => {}
    }
}

fn collect_expr_break_ranges(
    eval: &mut Evaluator,
    expr: &Expr,
    label: &str,
    env: &mut HashMap<String, Value>,
    depth: usize,
    out: &mut Vec<Value>,
) {
    if depth == 0 {
        return;
    }
    match &expr.kind {
        ExprKind::Break {
            label: Some(l),
            value: Some(v),
        } if l == label => {
            out.push(expr_range(eval, v, env, depth - 1));
        }
        ExprKind::DoBlock {
            label: inner_lbl,
            entries,
            tail,
            ..
        } => {
            if inner_lbl.as_deref() == Some(label) {
                return;
            }
            let mut inner_env = env.clone();
            collect_do_break_ranges(
                eval,
                entries,
                tail.as_deref(),
                label,
                &mut inner_env,
                depth - 1,
                out,
            );
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let mut then_env = env.clone();
            refine_condition(eval, cond, true, &mut then_env);
            collect_expr_break_ranges(eval, then_expr, label, &mut then_env, depth - 1, out);
            let mut else_env = env.clone();
            refine_condition(eval, cond, false, &mut else_env);
            collect_expr_break_ranges(eval, else_expr, label, &mut else_env, depth - 1, out);
        }
        ExprKind::MatchExpr { arms, .. } => {
            for arm in arms {
                let mut arm_env = env.clone();
                collect_expr_break_ranges(eval, &arm.body, label, &mut arm_env, depth - 1, out);
            }
        }
        _ => {}
    }
}

pub(crate) fn callable_value_result_space(
    eval: &mut Evaluator,
    callee: &Value,
    arg_shape: &Value,
    depth: usize,
) -> Value {
    if depth == 0 {
        return Value::UniversalSet;
    }
    match callee {
        Value::Computation(c) => {
            lambda_result_space(eval, c, arg_shape, None).unwrap_or(Value::UniversalSet)
        }
        Value::Nature(n) => Value::Nature(n.clone()),
        other => {
            if let Some(callable_trait) = eval.registry.callable_trait.clone() {
                if let Some(impl_sv) = eval
                    .registry
                    .get_implementation(&callable_trait, &other.nature())
                {
                    if let Some(rs_fn) = impl_sv.members.get("result_space").cloned() {
                        let mut args = BTreeMap::new();
                        args.insert("self".to_string(), other.clone());
                        args.insert("params".to_string(), arg_shape.clone());
                        if let Ok(crate::eval::Completion::Value(v)) = call::invoke_value_direct(
                            eval,
                            &rs_fn,
                            Value::Record(Rc::new(Record(args))),
                            None,
                        ) {
                            return v;
                        }
                    }
                }
            }
            Value::UniversalSet
        }
    }
}

fn refine_var(env: &mut HashMap<String, Value>, var: &str, fact: Value) {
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

fn refine_condition(eval: &Evaluator, cond: &Expr, branch: bool, env: &mut HashMap<String, Value>) {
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

/// Evaluates `candidate ∈ Signature` soundly (`02_exec_model.md#establishing-facts`).
pub fn check_signature_belongs(
    eval: &mut Evaluator,
    candidate: &Value,
    cs: &Signature,
    span: Option<Span>,
) -> Result<bool, Signal> {
    // 1. Candidate must implement `_Callable` (or be Computation/Nature pre-bootstrap).
    let is_callable = if let Some(callable_trait) = &eval.registry.callable_trait {
        eval.registry
            .implements(callable_trait, &candidate.nature())
    } else {
        matches!(candidate, Value::Computation(_) | Value::Nature(_))
    };
    if !is_callable {
        return Ok(false);
    }

    // 2. Check parameter space and defaults compatibility.
    if let Value::Nature(n) = candidate {
        if !n.is_struct() {
            return Ok(false);
        }
    }
    let (cand_ps, cand_pd) = call::resolve_callable_params(eval, candidate, span)?;

    // Every field in `cs.input` must exist in `cand_ps`.
    for k in cs.input.fields.keys() {
        if !cand_ps.fields.contains_key(k) {
            return Ok(false);
        }
    }
    // Every extra field in `cand_ps` must have a default in `cand_pd`.
    for k in cand_ps.fields.keys() {
        if !cs.input.fields.contains_key(k) && !cand_pd.0.contains_key(k) {
            return Ok(false);
        }
    }

    // Positional order compatibility: skip when the signature has an empty positional order.
    if !cs.param_order.is_empty() {
        let cand_order = call::resolve_callable_param_order(eval, candidate, &cand_ps, span)?;
        // Remove fields present in `cs.input` that are absent from `cs.param_order`
        // (callers using this signature must supply those fields by name).
        let filtered: Vec<&String> = cand_order
            .iter()
            .filter(|label| {
                !cs.input.fields.contains_key(*label) || cs.param_order.contains(*label)
            })
            .collect();
        if filtered.len() < cs.param_order.len()
            || !cs
                .param_order
                .iter()
                .zip(filtered.iter())
                .all(|(s, c)| s == *c)
        {
            return Ok(false);
        }
    }

    // Every completed record from `cs.input` + `cand_pd` must belong to `cand_ps`.
    for (k, cs_field_c) in &cs.input.fields {
        let cand_field_c = &cand_ps.fields[k];
        match sets::try_subset(
            eval,
            cs_field_c,
            cand_field_c,
            eval.config.proof_budget,
            span,
        )? {
            Some(true) => {}
            Some(false) => return Ok(false),
            None => {
                return Err(eval.trap_error(
                    format!("cannot establish parameter constraint inclusion for `{k}` in signature check"),
                    span,
                ));
            }
        }
    }
    // If `cand_ps` has a whole-record predicate, check implication from `cs.input.predicate`.
    if let Some(cand_pred) = &cand_ps.predicate {
        let implied = cs
            .input
            .predicate
            .as_ref()
            .is_some_and(|cs_pred| predicate_implies(eval, &cs.input, cs_pred, cand_pred))
            || prove_parameter_predicate(eval, &cs.input, &cand_pd, cand_pred);
        if !implied {
            return Err(eval.trap_error(
                "cannot establish candidate callable's whole-record parameter predicate over signature input",
                span,
            ));
        }
    }

    // 3. If no result constraint is present, we're done!
    let Some(res_constraint) = &cs.result else {
        return Ok(true);
    };

    if matches!(res_constraint, ResultConstraint::Dependent(_)) {
        if let Value::Computation(computation) = candidate {
            if results::known_no_normal_return(eval, computation, None) {
                return Ok(true);
            }
        }
    }

    // 4. Check value production and result range.
    match classify_value_producer(eval, candidate) {
        Some(false) => return Ok(false),
        Some(true) => {}
        None => {
            return Err(eval.trap_error(
                "cannot establish whether candidate callable is a value producer",
                span,
            ));
        }
    }

    let declared = match candidate {
        Value::Computation(comp) => comp.result_constraint(),
        _ => None,
    };
    if matches!(res_constraint, ResultConstraint::Dependent(_))
        || matches!(declared, Some(ResultConstraint::Dependent(_)))
    {
        return check_dependent_signature(
            eval,
            candidate,
            cs,
            &cand_pd,
            res_constraint,
            declared.as_ref(),
            span,
        );
    }
    let ResultConstraint::Fixed(res_constraint) = res_constraint else {
        unreachable!();
    };

    // An enforced annotation bounds every normally returned value. Identity
    // holds even across registry extensions, including for an open trait.
    if let Value::Computation(comp) = candidate {
        if let Some(ResultConstraint::Fixed(declared)) = comp.result_constraint() {
            let invariant = |v: &Value| match v {
                Value::Nature(_) | Value::EnumeratedSet(_) => true,
                Value::RangeSet(range) => {
                    matches!(range.bound_nature(), Nature::Int | Nature::Char)
                }
                _ => false,
            };
            if same(&declared, res_constraint)
                || ((is_pure(eval, candidate)
                    || (invariant(&declared) && invariant(res_constraint)))
                    && matches!(
                        sets::try_subset(
                            eval,
                            &declared,
                            res_constraint,
                            eval.config.proof_budget,
                            span
                        ),
                        Ok(Some(true))
                    ))
            {
                return Ok(true);
            }
        }
    }

    // Build completed input shape for `result_space`
    let mut completed_fields = cs.input.fields.clone();
    for (k, dv) in &cand_pd.0 {
        if !completed_fields.contains_key(k) {
            completed_fields.insert(
                k.clone(),
                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![dv.clone()]))),
            );
        }
    }
    let completed_shape = Value::Shape(Rc::new(Shape {
        fields: completed_fields,
        predicate: cs.input.predicate.clone(),
    }));

    let reported = match candidate {
        Value::Computation(c) => lambda_result_space(eval, c, &completed_shape, span)?,
        Value::Nature(n) => Value::Nature(n.clone()),
        other => {
            let callable_trait = eval.registry.callable_trait.clone().unwrap();
            let impl_sv = eval
                .registry
                .get_implementation(&callable_trait, &other.nature())
                .unwrap();
            let rs_fn = impl_sv.members.get("result_space").unwrap();
            let mut args = BTreeMap::new();
            args.insert("self".to_string(), other.clone());
            args.insert("params".to_string(), completed_shape);
            match call::invoke_value_direct(
                eval,
                rs_fn,
                Value::Record(Rc::new(Record(args))),
                span,
            )? {
                crate::eval::Completion::Value(v) => v,
                crate::eval::Completion::NoValue => {
                    return Err(eval.trap_error(
                        "`_Callable.result_space` completed without yielding a set",
                        span,
                    ));
                }
            }
        }
    };

    // For effectful callables, first check guaranteed post-registration return states.
    if !is_pure(eval, candidate) {
        if let Value::Computation(comp) = candidate {
            let extra = collect_guaranteed_registrations(eval, comp);
            if !extra.is_empty()
                && check_subset_with_registrations(eval, &reported, res_constraint, &extra)
            {
                return Ok(true);
            }
        }
    }

    // Check `reported ⊆ res_constraint` in entry state.
    match sets::try_subset(
        eval,
        &reported,
        res_constraint,
        eval.config.proof_budget,
        span,
    )? {
        Some(true) => {
            if is_pure(eval, candidate)
                || matches!(candidate, Value::Nature(_))
                || !constraint_depends_on_open_trait(eval, res_constraint)
            {
                return Ok(true);
            }
            Err(eval.trap_error(
                "cannot establish result constraint in all reachable return registry states for effectful callable",
                span,
            ))
        }
        Some(false) => {
            if !is_pure(eval, candidate) && constraint_depends_on_open_trait(eval, res_constraint) {
                return Err(eval.trap_error(
                    "cannot establish whether effectful callable registers open trait before returning",
                    span,
                ));
            }
            Ok(false)
        }
        None => {
            // If `reported` and `res_constraint` are demonstrably disjoint (e.g., `{42}` vs `string`), return false!
            if let Ok(crate::eval::sets::BelongsRange::AlwaysFalse) = sets::belongs_range(
                eval,
                res_constraint,
                &reported,
                eval.config.proof_budget,
                span,
            ) {
                if !reported.is_empty_enumerated_set() {
                    return Ok(false);
                }
            }
            let _ = same_nature;
            Err(eval.trap_error(
                format!("cannot establish whether callable result range `{reported}` is a subset of `{res_constraint}`"),
                span,
            ))
        }
    }
}

fn predicate_implies(
    eval: &Evaluator,
    input: &Shape,
    cs_pred: &Computation,
    cand_pred: &Computation,
) -> bool {
    if crate::model::same::same_computation(cs_pred, cand_pred) {
        return true;
    }
    if let Some(relation) = parameter_belonging(cs_pred) {
        if parameter_belonging(cand_pred) == Some(relation) {
            return true;
        }
    }
    let (
        Computation::PredicateLambda {
            expr: cs_expr,
            captures: cs_caps,
            ..
        },
        Computation::PredicateLambda {
            expr: cand_expr,
            captures: cand_caps,
            ..
        },
    ) = (cs_pred, cand_pred)
    else {
        return false;
    };

    // Pattern: `param ∈ f(receiver)` vs `param ∈ g(receiver)`
    if let (
        ExprKind::Binary {
            op: BinaryOp::In,
            left: l1,
            right: r1,
        },
        ExprKind::Binary {
            op: BinaryOp::In,
            left: l2,
            right: r2,
        },
    ) = (&cs_expr.kind, &cand_expr.kind)
    {
        if let (ExprKind::Ident(p1), ExprKind::Ident(p2)) = (&l1.kind, &l2.kind) {
            if p1 == p2 {
                if let (
                    ExprKind::Call {
                        callee: c1,
                        args:
                            CallArgs::Positional {
                                unnamed: u1,
                                named: n1,
                            },
                    },
                    ExprKind::Call {
                        callee: c2,
                        args:
                            CallArgs::Positional {
                                unnamed: u2,
                                named: n2,
                            },
                    },
                ) = (&r1.kind, &r2.kind)
                {
                    if u1.len() == 1 && n1.is_empty() && u2.len() == 1 && n2.is_empty() {
                        let (a1, a2) = (&u1[0], &u2[0]);
                        if let (
                            ExprKind::Ident(fn1),
                            ExprKind::Ident(arg1),
                            ExprKind::Ident(fn2),
                            ExprKind::Ident(arg2),
                        ) = (&c1.kind, &a1.kind, &c2.kind, &a2.kind)
                        {
                            if arg1 == arg2 {
                                let v1 = lookup_cap_or_global(eval, cs_caps, fn1);
                                let v2 = lookup_cap_or_global(eval, cand_caps, fn2);
                                if let (
                                    Some(Value::Computation(n1)),
                                    Some(Value::Computation(n2)),
                                ) = (v1, v2)
                                {
                                    if let (
                                        Computation::Native {
                                            id: NativeId::ComputeParamSpace,
                                            ..
                                        },
                                        Computation::Native { id: id2, .. },
                                    ) = (n1.as_ref(), n2.as_ref())
                                    {
                                        let self_c = input.fields.get(arg1);
                                        if *id2 == NativeId::ComputeLambdaParamSpace
                                            && matches!(
                                                self_c,
                                                Some(Value::Nature(Nature::Computation))
                                            )
                                        {
                                            return true;
                                        }
                                        if *id2 == NativeId::NaturesConstructionArgs
                                            && matches!(self_c, Some(Value::Nature(Nature::Nature)))
                                        {
                                            return true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

fn lookup_cap_or_global<'a>(
    eval: &'a Evaluator,
    caps: &'a [(String, Value)],
    name: &str,
) -> Option<&'a Value> {
    caps.iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
        .or_else(|| eval.env.globals.get(name).map(|b| &b.value))
}

fn collect_guaranteed_registrations(
    eval: &Evaluator,
    comp: &Computation,
) -> Vec<(Rc<crate::model::Trait>, Nature)> {
    let Computation::UserLambda { body, captures, .. } = comp else {
        return Vec::new();
    };
    let cap_map: HashMap<&str, Value> = captures
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    let mut env = cap_map;
    let mut out = Vec::new();
    collect_stmt_registrations(eval, body, &mut env, &mut out);
    out
}

fn collect_stmt_registrations(
    eval: &Evaluator,
    stmt: &Stmt,
    env: &mut HashMap<&str, Value>,
    out: &mut Vec<(Rc<crate::model::Trait>, Nature)>,
) {
    match &stmt.kind {
        StmtKind::Expr(e) => collect_expr_registrations(eval, e, env, out),
        StmtKind::Block { entries, .. } => {
            for s in entries {
                collect_stmt_registrations(eval, s, env, out);
            }
        }
        _ => {}
    }
}

fn collect_expr_registrations(
    eval: &Evaluator,
    expr: &Expr,
    env: &mut HashMap<&str, Value>,
    out: &mut Vec<(Rc<crate::model::Trait>, Nature)>,
) {
    match &expr.kind {
        ExprKind::DoBlock { entries, tail, .. } => {
            for s in entries {
                collect_stmt_registrations(eval, s, env, out);
            }
            if let Some(t) = tail {
                collect_expr_registrations(eval, t, env, out);
            }
        }
        ExprKind::Call { callee, args } => {
            let is_impl = if let ExprKind::Ident(name) = &callee.kind {
                env.get(name.as_str())
                    .or_else(|| eval.env.globals.get(name).map(|b| &b.value))
                    .is_some_and(|v| {
                        matches!(
                            v,
                            Value::Computation(c)
                                if matches!(
                                    c.as_ref(),
                                    Computation::Native {
                                        id: NativeId::TraitsImplement,
                                        ..
                                    }
                                )
                        )
                    })
            } else {
                false
            };
            if is_impl {
                if let CallArgs::Named(fields) = args {
                    let mut tr = None;
                    let mut nat = None;
                    for f in fields {
                        let resolved = resolve_static_val(eval, &f.value, env);
                        if f.name == "trait" {
                            if let Some(Value::Trait(t)) = resolved {
                                tr = Some(t);
                            }
                        } else if f.name == "on" {
                            if let Some(Value::Nature(n)) = resolved {
                                nat = Some(n);
                            }
                        }
                    }
                    if let (Some(t), Some(n)) = (tr, nat) {
                        out.push((t, n));
                    }
                }
            }
        }
        _ => {}
    }
}

fn resolve_static_val(eval: &Evaluator, expr: &Expr, env: &HashMap<&str, Value>) -> Option<Value> {
    match &expr.kind {
        ExprKind::Ident(n) => env
            .get(n.as_str())
            .cloned()
            .or_else(|| eval.env.globals.get(n).map(|b| b.value.clone())),
        _ => None,
    }
}

fn check_subset_with_registrations(
    eval: &Evaluator,
    reported: &Value,
    target: &Value,
    extra: &[(Rc<crate::model::Trait>, Nature)],
) -> bool {
    let Value::Trait(tr) = target else {
        return false;
    };
    let check_nat = |nat: &Nature| {
        eval.registry.implements(tr, nat)
            || extra.iter().any(|(et, en)| {
                crate::model::same_nature(en, nat)
                    && crate::model::same::same_computation(&et.factory, &tr.factory)
            })
    };
    match reported {
        Value::Nature(n) => check_nat(n),
        Value::EnumeratedSet(es) => es.0.iter().all(|v| check_nat(&v.nature())),
        _ => false,
    }
}

pub(crate) fn constraint_depends_on_open_trait(eval: &Evaluator, v: &Value) -> bool {
    match v {
        Value::Trait(t) => !eval.registry.is_trait_sealed(t),
        Value::DerefSet(ds) => constraint_depends_on_open_trait(eval, &ds.0),
        Value::ComposedSet(cs) => match cs.as_ref() {
            crate::model::ComposedSet::Union(a, b)
            | crate::model::ComposedSet::Intersection(a, b) => {
                constraint_depends_on_open_trait(eval, a)
                    || constraint_depends_on_open_trait(eval, b)
            }
            crate::model::ComposedSet::Complement(s) => constraint_depends_on_open_trait(eval, s),
        },
        _ => false,
    }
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

fn deref_expr_range(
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

fn index_expr_range(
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

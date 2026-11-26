use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::{call, sets, Evaluator, Signal};
use crate::model::{
    same, same_nature, CallableSet, ChirpInt, Computation, EnumeratedSet, NativeId, Nature,
    Record, Shape, Value,
};
use crate::syntax::ast::{BinaryOp, CallArgs, Expr, ExprKind, Stmt, StmtKind, UnaryOp};

/// Conservative purity check (`_is_pure`).
pub fn is_pure(eval: &Evaluator, v: &Value) -> bool {
    let Value::Computation(comp) = v else {
        return false;
    };
    is_comp_pure(eval, comp)
}

pub fn is_comp_pure(eval: &Evaluator, comp: &Computation) -> bool {
    match comp {
        Computation::Native { id, .. } => id.is_pure(),
        Computation::PredicateLambda { expr, captures, .. } => {
            let cap_map: HashMap<&str, &Value> =
                captures.iter().map(|(k, v)| (k.as_str(), v)).collect();
            expr_is_pure(eval, expr, &cap_map)
        }
        Computation::UserLambda {
            body,
            captures,
            param_space,
            ..
        } => {
            let cap_map: HashMap<&str, &Value> =
                captures.iter().map(|(k, v)| (k.as_str(), v)).collect();
            let _ = param_space;
            stmt_is_pure(eval, body, &cap_map)
        }
    }
}

fn stmt_is_pure(eval: &Evaluator, stmt: &Stmt, caps: &HashMap<&str, &Value>) -> bool {
    match &stmt.kind {
        StmtKind::Let {
            constraint, init, ..
        } => {
            constraint.as_ref().is_none_or(|c| expr_is_pure(eval, c, caps))
                && expr_is_pure(eval, init, caps)
        }
        StmtKind::Assign { value, .. } => {
            // In Chirp, captures are by-value so any reassignable binding is local to this invocation!
            expr_is_pure(eval, value, caps)
        }
        StmtKind::Break | StmtKind::Continue => true,
        StmtKind::Expr(e) => expr_is_pure(eval, e, caps),
        StmtKind::Block { entries } => entries.iter().all(|s| stmt_is_pure(eval, s, caps)),
        StmtKind::While { cond, body } => {
            expr_is_pure(eval, cond, caps) && stmt_is_pure(eval, body, caps)
        }
        StmtKind::For { source, body, .. } => {
            expr_is_pure(eval, source, caps) && stmt_is_pure(eval, body, caps)
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_is_pure(eval, cond, caps)
                && stmt_is_pure(eval, then_branch, caps)
                && else_branch.as_ref().is_none_or(|e| stmt_is_pure(eval, e, caps))
        }
        StmtKind::Match { subject, arms } => {
            expr_is_pure(eval, subject, caps)
                && arms.iter().all(|a| {
                    let sel_ok = match &a.selector {
                        crate::syntax::ast::MatchSelector::Value(e)
                        | crate::syntax::ast::MatchSelector::Set(e) => expr_is_pure(eval, e, caps),
                    };
                    sel_ok && stmt_is_pure(eval, &a.body, caps)
                })
        }
    }
}

fn expr_is_pure(eval: &Evaluator, expr: &Expr, caps: &HashMap<&str, &Value>) -> bool {
    match &expr.kind {
        ExprKind::Ident(_)
        | ExprKind::IntLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::EnumDef { .. } => true,
        ExprKind::Unary { expr: inner, .. } => expr_is_pure(eval, inner, caps),
        ExprKind::Binary { left, right, .. } => {
            expr_is_pure(eval, left, caps) && expr_is_pure(eval, right, caps)
        }
        ExprKind::Member { object, .. } => expr_is_pure(eval, object, caps),
        ExprKind::Index { object, index } => {
            expr_is_pure(eval, object, caps) && expr_is_pure(eval, index, caps)
        }
        ExprKind::EnumeratedSet(items) => items.iter().all(|e| expr_is_pure(eval, e, caps)),
        ExprKind::RecordLit(fields) => fields.iter().all(|f| expr_is_pure(eval, &f.value, caps)),
        ExprKind::PredicateSet { domain, .. } => {
            domain.as_ref().is_none_or(|d| expr_is_pure(eval, d, caps))
        }
        ExprKind::ShapeExpr { fields, .. } => {
            fields.iter().all(|f| expr_is_pure(eval, &f.constraint, caps))
        }
        ExprKind::StructDef { slots, .. } => slots.iter().all(|s| {
            expr_is_pure(eval, &s.constraint, caps)
                && s.default.as_ref().is_none_or(|d| expr_is_pure(eval, d, caps))
        }),
        ExprKind::Lambda { params, .. } => params.iter().all(|p| {
            p.constraint.as_ref().is_none_or(|c| expr_is_pure(eval, c, caps))
                && p.default.as_ref().is_none_or(|d| expr_is_pure(eval, d, caps))
        }),
        ExprKind::CallableSet { params, result, .. } => {
            params
                .iter()
                .all(|p| p.constraint.as_ref().is_none_or(|c| expr_is_pure(eval, c, caps)))
                && result.as_ref().is_none_or(|r| expr_is_pure(eval, r, caps))
        }
        ExprKind::DoBlock { entries, tail } => {
            entries.iter().all(|s| stmt_is_pure(eval, s, caps)) && expr_is_pure(eval, tail, caps)
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_is_pure(eval, cond, caps)
                && expr_is_pure(eval, then_expr, caps)
                && expr_is_pure(eval, else_expr, caps)
        }
        ExprKind::MatchExpr { subject, arms } => {
            expr_is_pure(eval, subject, caps)
                && arms.iter().all(|a| {
                    let sel_ok = match &a.selector {
                        crate::syntax::ast::MatchSelector::Value(e)
                        | crate::syntax::ast::MatchSelector::Set(e) => expr_is_pure(eval, e, caps),
                    };
                    sel_ok && expr_is_pure(eval, &a.body, caps)
                })
        }
        ExprKind::Call { callee, args } => {
            let args_pure = match args {
                CallArgs::Empty => true,
                CallArgs::Single(e) => expr_is_pure(eval, e, caps),
                CallArgs::Named(fs) => fs.iter().all(|f| expr_is_pure(eval, &f.value, caps)),
            };
            if !args_pure || !expr_is_pure(eval, callee, caps) {
                return false;
            }
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(cap_v) = caps.get(name.as_str()) {
                    return is_callee_value_pure(eval, cap_v);
                }
                if let Some(b) = eval.env.globals.get(name) {
                    return is_callee_value_pure(eval, &b.value);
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
    }
}

fn is_callee_value_pure(eval: &Evaluator, v: &Value) -> bool {
    match v {
        Value::Computation(c) => is_comp_pure(eval, c),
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
        Computation::PredicateLambda { expr, captures, .. } => {
            let cap_map: HashMap<&str, &Value> =
                captures.iter().map(|(k, v)| (k.as_str(), v)).collect();
            expr_is_terminating(eval, expr, &cap_map)
        }
        Computation::UserLambda { body, captures, .. } => {
            let cap_map: HashMap<&str, &Value> =
                captures.iter().map(|(k, v)| (k.as_str(), v)).collect();
            stmt_is_terminating(eval, body, &cap_map)
        }
    }
}

fn stmt_is_terminating(eval: &Evaluator, stmt: &Stmt, caps: &HashMap<&str, &Value>) -> bool {
    match &stmt.kind {
        StmtKind::Let {
            constraint, init, ..
        } => {
            constraint
                .as_ref()
                .is_none_or(|c| expr_is_terminating(eval, c, caps))
                && expr_is_terminating(eval, init, caps)
        }
        StmtKind::Assign { value, .. } => expr_is_terminating(eval, value, caps),
        StmtKind::Break | StmtKind::Continue => true,
        StmtKind::Expr(e) => expr_is_terminating(eval, e, caps),
        StmtKind::Block { entries } => entries.iter().all(|s| stmt_is_terminating(eval, s, caps)),
        StmtKind::While { .. } | StmtKind::For { .. } => false,
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_is_terminating(eval, cond, caps)
                && stmt_is_terminating(eval, then_branch, caps)
                && else_branch
                    .as_ref()
                    .is_none_or(|e| stmt_is_terminating(eval, e, caps))
        }
        StmtKind::Match { subject, arms } => {
            expr_is_terminating(eval, subject, caps)
                && arms.iter().all(|a| {
                    let sel_ok = match &a.selector {
                        crate::syntax::ast::MatchSelector::Value(e)
                        | crate::syntax::ast::MatchSelector::Set(e) => {
                            expr_is_terminating(eval, e, caps)
                        }
                    };
                    sel_ok && stmt_is_terminating(eval, &a.body, caps)
                })
        }
    }
}

fn expr_is_terminating(eval: &Evaluator, expr: &Expr, caps: &HashMap<&str, &Value>) -> bool {
    match &expr.kind {
        ExprKind::Ident(_)
        | ExprKind::IntLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::EnumDef { .. } => true,
        ExprKind::Unary { expr: inner, .. } => expr_is_terminating(eval, inner, caps),
        ExprKind::Binary { op, left, right } => {
            if matches!(op, BinaryOp::In | BinaryOp::SubsetEq | BinaryOp::Subset) {
                return false;
            }
            expr_is_terminating(eval, left, caps) && expr_is_terminating(eval, right, caps)
        }
        ExprKind::Member { object, .. } => expr_is_terminating(eval, object, caps),
        ExprKind::Index { object, index } => {
            expr_is_terminating(eval, object, caps) && expr_is_terminating(eval, index, caps)
        }
        ExprKind::EnumeratedSet(items) => items.iter().all(|e| expr_is_terminating(eval, e, caps)),
        ExprKind::RecordLit(fields) => fields
            .iter()
            .all(|f| expr_is_terminating(eval, &f.value, caps)),
        ExprKind::PredicateSet { domain, .. } => domain
            .as_ref()
            .is_none_or(|d| expr_is_terminating(eval, d, caps)),
        ExprKind::ShapeExpr { fields, .. } => fields
            .iter()
            .all(|f| expr_is_terminating(eval, &f.constraint, caps)),
        ExprKind::StructDef { slots, .. } => slots.iter().all(|s| {
            expr_is_terminating(eval, &s.constraint, caps)
                && s.default
                    .as_ref()
                    .is_none_or(|d| expr_is_terminating(eval, d, caps))
        }),
        ExprKind::Lambda { params, .. } => params.iter().all(|p| {
            p.constraint
                .as_ref()
                .is_none_or(|c| expr_is_terminating(eval, c, caps))
                && p.default
                    .as_ref()
                    .is_none_or(|d| expr_is_terminating(eval, d, caps))
        }),
        ExprKind::CallableSet { params, result, .. } => {
            params.iter().all(|p| {
                p.constraint
                    .as_ref()
                    .is_none_or(|c| expr_is_terminating(eval, c, caps))
            }) && result
                .as_ref()
                .is_none_or(|r| expr_is_terminating(eval, r, caps))
        }
        ExprKind::DoBlock { entries, tail } => {
            entries.iter().all(|s| stmt_is_terminating(eval, s, caps))
                && expr_is_terminating(eval, tail, caps)
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_is_terminating(eval, cond, caps)
                && expr_is_terminating(eval, then_expr, caps)
                && expr_is_terminating(eval, else_expr, caps)
        }
        ExprKind::MatchExpr { subject, arms } => {
            expr_is_terminating(eval, subject, caps)
                && arms.iter().all(|a| {
                    let sel_ok = match &a.selector {
                        crate::syntax::ast::MatchSelector::Value(e)
                        | crate::syntax::ast::MatchSelector::Set(e) => {
                            expr_is_terminating(eval, e, caps)
                        }
                    };
                    sel_ok && expr_is_terminating(eval, &a.body, caps)
                })
        }
        ExprKind::Call { callee, args } => {
            let args_term = match args {
                CallArgs::Empty => true,
                CallArgs::Single(e) => expr_is_terminating(eval, e, caps),
                CallArgs::Named(fs) => fs
                    .iter()
                    .all(|f| expr_is_terminating(eval, &f.value, caps)),
            };
            if !args_term || !expr_is_terminating(eval, callee, caps) {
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

/// Checks whether a value is definitively a value producer (`Some(true)`), definitively NOT
/// a value producer (`Some(false)`), or undecided (`None`).
pub fn classify_value_producer(eval: &Evaluator, v: &Value) -> Option<bool> {
    let Value::Computation(comp) = v else {
        if matches!(v, Value::Nature(_)) {
            return Some(true);
        }
        return None;
    };
    match comp.as_ref() {
        Computation::Native { id, .. } => Some(id.is_value_producer()),
        Computation::PredicateLambda { .. } => Some(true),
        Computation::UserLambda { body, captures, .. } => {
            let cap_map: HashMap<&str, &Value> =
                captures.iter().map(|(k, v)| (k.as_str(), v)).collect();
            classify_stmt_value_producer(eval, body, &cap_map)
        }
    }
}

pub fn is_value_producer(eval: &Evaluator, v: &Value) -> bool {
    classify_value_producer(eval, v) == Some(true)
}

fn classify_stmt_value_producer(
    eval: &Evaluator,
    stmt: &Stmt,
    caps: &HashMap<&str, &Value>,
) -> Option<bool> {
    match &stmt.kind {
        StmtKind::Expr(e) => classify_expr_value_producer(eval, e, caps),
        _ => Some(false),
    }
}

fn classify_expr_value_producer(
    eval: &Evaluator,
    expr: &Expr,
    caps: &HashMap<&str, &Value>,
) -> Option<bool> {
    match &expr.kind {
        ExprKind::DoBlock { tail, .. } => classify_expr_value_producer(eval, tail, caps),
        ExprKind::IfExpr {
            then_expr,
            else_expr,
            ..
        } => {
            let a = classify_expr_value_producer(eval, then_expr, caps);
            let b = classify_expr_value_producer(eval, else_expr, caps);
            match (a, b) {
                (Some(true), Some(true)) => Some(true),
                (Some(false), _) | (_, Some(false)) => Some(false),
                _ => None,
            }
        }
        ExprKind::MatchExpr { arms, .. } => {
            let mut all_true = true;
            for a in arms {
                match classify_expr_value_producer(eval, &a.body, caps) {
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
        ExprKind::Call { callee, .. } => {
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(v) = caps.get(name.as_str()) {
                    return classify_value_producer(eval, v);
                }
                if let Some(b) = eval.env.globals.get(name) {
                    return classify_value_producer(eval, &b.value);
                }
            }
            None
        }
        _ => Some(true),
    }
}

/// Conservative value-range analysis for a computation over argument set `params`.
pub fn lambda_result_space(
    eval: &mut Evaluator,
    comp: &Computation,
    params: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    match comp {
        Computation::Native { id, .. } => Ok(native_result_space(eval, *id)),
        Computation::PredicateLambda { .. } => Ok(Value::EnumeratedSet(Rc::new(EnumeratedSet(
            vec![Value::Bool(true), Value::Bool(false)],
        )))),
        Computation::UserLambda {
            param_space,
            captures,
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
            let _ = span;
            Ok(stmt_range(eval, body, &mut env_constraints, 16))
        }
    }
}

fn native_result_space(_eval: &Evaluator, id: NativeId) -> Value {
    match id {
        NativeId::ValuesSame
        | NativeId::NaturesIsStructNature
        | NativeId::TraitsImplements
        | NativeId::ComputeIsPure
        | NativeId::ComputeIsTerminating
        | NativeId::SetsEnumerable
        | NativeId::SetsFinite
        | NativeId::SetsCoextensive
        | NativeId::SetsIsSet => Value::Nature(Nature::Bool),
        NativeId::NaturesNatureOf | NativeId::TraitsMake => Value::Nature(Nature::Nature),
        NativeId::NaturesConstructionArgs | NativeId::ComputeLambdaParamSpace => {
            Value::Nature(Nature::Shape)
        }
        NativeId::NaturesConstructionDefaults | NativeId::ComputeLambdaParamDefaults => {
            Value::Nature(Nature::Record)
        }
        NativeId::ComputeLambdaResultSpace | NativeId::SetsNaturesInSet => Value::UniversalSet,
        NativeId::IoInput => Value::Nature(Nature::String),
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
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vals))))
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
                eval_static_const(c_expr, env).unwrap_or(Value::UniversalSet)
            } else {
                expr_range(eval, init, env, depth - 1)
            };
            env.insert(name.clone(), c);
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        _ => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
    }
}

fn eval_static_const(expr: &Expr, env: &HashMap<String, Value>) -> Option<Value> {
    if let ExprKind::Ident(n) = &expr.kind {
        if let Some(Value::EnumeratedSet(es)) = env.get(n) {
            if es.0.len() == 1 {
                return Some(es.0[0].clone());
            }
        }
    }
    None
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
        ExprKind::CharLit(c) => Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Char(
            crate::model::CodePoint::from_char(*c),
        )]))),
        ExprKind::StringLit(s) => {
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::String(
                crate::model::ChirpString::from_str(s),
            )])))
        }
        ExprKind::Ident(name) => env
            .get(name)
            .cloned()
            .or_else(|| eval.env.globals.get(name).map(|b| {
                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![b.value.clone()])))
            }))
            .unwrap_or(Value::UniversalSet),
        ExprKind::Unary { op, expr: inner } => match op {
            UnaryOp::Neg => {
                let r = expr_range(eval, inner, env, depth - 1);
                if let Value::EnumeratedSet(es) = &r {
                    if es.0.len() == 1 {
                        if let Value::Int(i) = &es.0[0] {
                            return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                Value::Int(i.neg()),
                            ])));
                        }
                    }
                }
                Value::Nature(Nature::Int)
            }
            UnaryOp::Not => Value::Nature(Nature::Bool),
            UnaryOp::Complement => Value::Nature(Nature::ComposedSet),
            UnaryOp::Deref => Value::Nature(Nature::DerefSet),
        },
        ExprKind::Binary { op, .. } => match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                Value::Nature(Nature::Int)
            }
            BinaryOp::Or
            | BinaryOp::And
            | BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge
            | BinaryOp::In
            | BinaryOp::SubsetEq
            | BinaryOp::Subset => Value::Nature(Nature::Bool),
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
            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::EnumeratedSet(
                Rc::new(EnumeratedSet::from_values(singletons)),
            )])))
        }
        ExprKind::RecordLit(_) => Value::Nature(Nature::Record),
        ExprKind::PredicateSet { .. } => Value::Nature(Nature::PredicateSet),
        ExprKind::ShapeExpr { .. } => Value::Nature(Nature::Shape),
        ExprKind::StructDef { .. } | ExprKind::EnumDef { .. } => Value::Nature(Nature::Nature),
        ExprKind::Lambda { .. } => Value::Nature(Nature::Computation),
        ExprKind::CallableSet { .. } => Value::Nature(Nature::CallableSet),
        ExprKind::DoBlock { entries, tail } => {
            let mut inner_env = env.clone();
            for s in entries {
                let _ = stmt_range(eval, s, &mut inner_env, depth - 1);
            }
            expr_range(eval, tail, &mut inner_env, depth - 1)
        }
        ExprKind::IfExpr {
            then_expr,
            else_expr,
            ..
        } => {
            let a = expr_range(eval, then_expr, env, depth - 1);
            let b = expr_range(eval, else_expr, env, depth - 1);
            union_ranges(a, b)
        }
        ExprKind::MatchExpr { arms, .. } => {
            let mut acc: Option<Value> = None;
            for a in arms {
                let r = expr_range(eval, &a.body, env, depth - 1);
                acc = Some(match acc {
                    None => r,
                    Some(prev) => union_ranges(prev, r),
                });
            }
            acc.unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())))
        }
        ExprKind::Call { callee, .. } => {
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(callee_val) = eval_static_const(callee, env).or_else(|| {
                    eval.env.globals.get(name).map(|b| b.value.clone())
                }) {
                    match &callee_val {
                        Value::Computation(c) => {
                            if let Ok(r) = lambda_result_space(eval, c, &Value::UniversalSet, None) {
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
                                    fv.clone(),
                                ])));
                            }
                        }
                        Value::StructValue(sv) => {
                            if let Some(fv) = sv.members.get(field) {
                                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                    fv.clone(),
                                ])));
                            }
                        }
                        Value::Nature(Nature::Struct(sd)) => {
                            if let Some(fc) = sd.shape.fields.get(field) {
                                return fc.clone();
                            }
                        }
                        _ => {}
                    }
                }
            }
            if let Value::Nature(Nature::Struct(sd)) = &obj_r {
                if let Some(fc) = sd.shape.fields.get(field) {
                    return fc.clone();
                }
            }
            if let Value::Shape(sh) = &obj_r {
                if let Some(fc) = sh.fields.get(field) {
                    return fc.clone();
                }
            }
            Value::UniversalSet
        }
        ExprKind::Index { object, .. } => {
            if let Value::Nature(Nature::String) = expr_range(eval, object, env, depth - 1) {
                Value::Nature(Nature::Char)
            } else {
                Value::UniversalSet
            }
        }
    }
}

fn union_ranges(a: Value, b: Value) -> Value {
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

/// Evaluates `candidate ∈ CallableSet` soundly (`02_exec_model.md#establishing-facts`).
pub fn check_callable_set_belongs(
    eval: &mut Evaluator,
    candidate: &Value,
    cs: &CallableSet,
    span: Option<Span>,
) -> Result<bool, Signal> {
    // 1. Candidate must implement `_Callable` (or be Computation/Nature pre-bootstrap).
    let is_callable = if let Some(callable_trait) = &eval.registry.callable_trait {
        eval.registry.implements(callable_trait, &candidate.nature())
    } else {
        matches!(candidate, Value::Computation(_) | Value::Nature(_))
    };
    if !is_callable {
        return Ok(false);
    }

    // 2. Check parameter space and defaults compatibility.
    let (cand_ps, cand_pd) = call::resolve_callable_signature(eval, candidate, span)?;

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

    // Every completed record from `cs.input` + `cand_pd` must belong to `cand_ps`.
    for (k, cs_field_c) in &cs.input.fields {
        let cand_field_c = &cand_ps.fields[k];
        match sets::try_subset(eval, cs_field_c, cand_field_c, eval.config.proof_budget, span)? {
            Some(true) => {}
            Some(false) => return Ok(false),
            None => {
                return Err(eval.trap_error(
                    format!("cannot establish parameter constraint inclusion for `{k}` in callable set check"),
                    span,
                ));
            }
        }
    }
    // If `cand_ps` has a whole-record predicate, require matching predicate unless trivial.
    if let Some(cand_pred) = &cand_ps.predicate {
        match &cs.input.predicate {
            Some(cs_pred) if crate::model::same::same_computation(cs_pred, cand_pred) => {}
            _ => {
                return Err(eval.trap_error(
                    "cannot establish candidate callable's whole-record parameter predicate over callable set input",
                    span,
                ));
            }
        }
    }

    // 3. If no result constraint is present, we're done!
    let Some(res_constraint) = &cs.result else {
        return Ok(true);
    };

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
            match call::invoke_value_direct(eval, rs_fn, Value::Record(Rc::new(Record(args))), span)?
            {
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

    // Check `reported ⊆ res_constraint`.
    match sets::try_subset(eval, &reported, res_constraint, eval.config.proof_budget, span)? {
        Some(true) => {
            // If `candidate` is pure, entry registry state == return registry state!
            if is_pure(eval, candidate) || matches!(candidate, Value::Nature(_)) {
                return Ok(true);
            }
            // If `res_constraint` does not depend on open-trait absences (e.g. `int`, `string`, sealed trait),
            // or if `reported` holds in every extension, it holds in every return state!
            if !constraint_depends_on_open_trait(eval, res_constraint) {
                return Ok(true);
            }
            // Check if effectful body registers a trait before returning (Phase 4 expands this!).
            Err(eval.trap_error(
                "cannot establish result constraint in all reachable return registry states for effectful callable",
                span,
            ))
        }
        Some(false) => Ok(false),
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
            // Check if candidate's body is a single literal or nature disjoint from `res_constraint`
            let _ = same_nature;
            Err(eval.trap_error(
                format!("cannot establish whether callable result range `{reported}` is a subset of `{res_constraint}`"),
                span,
            ))
        }
    }
}

fn constraint_depends_on_open_trait(eval: &Evaluator, v: &Value) -> bool {
    match v {
        Value::Trait(t) => !eval.registry.is_trait_sealed(t),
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

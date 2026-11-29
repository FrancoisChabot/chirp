use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::{analysis, sets, Evaluator};
use crate::model::{
    same, same_nature, ChirpInt, ComposedSet, Computation, EnumValue, EnumeratedSet, LabelSet,
    Nature, RangeKind, RangeSet, Shape, Signature, Value,
};
use crate::syntax::ast::{
    BinaryOp, CallArgs, Expr, ExprKind, PredicateClause, Stmt, StmtKind, UnaryOp,
};

const MAX_LEX_DEPTH: usize = 32;

#[derive(Clone)]
struct LexBinding {
    declared: Value,
    refined: Value,
}

type LexEnv = HashMap<String, LexBinding>;

/// Runs the lexical warning pass (`disjoint-natures` and `singleton-mut-constraint`)
/// on a reachable top-level statement.
pub fn check_stmt_warnings(eval: &mut Evaluator, stmt: &Stmt) {
    let mut env = LexEnv::new();
    let _ = analyze_stmt(eval, stmt, &mut env, MAX_LEX_DEPTH);
}

fn lookup_binding(eval: &Evaluator, env: &LexEnv, name: &str) -> Option<LexBinding> {
    if let Some(b) = env.get(name) {
        return Some(b.clone());
    }
    eval.env.get(name).map(|b| LexBinding {
        declared: b.constraint.clone(),
        refined: b.constraint.clone(),
    })
}

fn invalidate_vars(eval: &Evaluator, env: &mut LexEnv, vars: &[String]) {
    for var in vars {
        if let Some(b) = env.get_mut(var) {
            b.refined = b.declared.clone();
        } else if let Some(g) = eval.env.get(var) {
            env.insert(
                var.clone(),
                LexBinding {
                    declared: g.constraint.clone(),
                    refined: g.constraint.clone(),
                },
            );
        }
    }
}

fn collect_assigned_vars_stmt_deep(stmt: &Stmt, out: &mut Vec<String>) {
    match &stmt.kind {
        StmtKind::Let {
            constraint, init, ..
        } => {
            if let Some(c) = constraint {
                collect_assigned_vars_expr_deep(c, out);
            }
            collect_assigned_vars_expr_deep(init, out);
        }
        StmtKind::LetDestructure { items, init, .. } => {
            for item in items {
                if let Some(c) = &item.constraint {
                    collect_assigned_vars_expr_deep(c, out);
                }
            }
            collect_assigned_vars_expr_deep(init, out);
        }
        StmtKind::Assign { target, value, .. } => {
            out.push(target.clone());
            collect_assigned_vars_expr_deep(value, out);
        }
        StmtKind::Expr(e) => collect_assigned_vars_expr_deep(e, out),
        StmtKind::Block { entries, .. } => {
            for s in entries {
                collect_assigned_vars_stmt_deep(s, out);
            }
        }
        StmtKind::While { cond, body, .. } => {
            collect_assigned_vars_expr_deep(cond, out);
            collect_assigned_vars_stmt_deep(body, out);
        }
        StmtKind::For { source, body, .. } => {
            collect_assigned_vars_expr_deep(source, out);
            collect_assigned_vars_stmt_deep(body, out);
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_assigned_vars_expr_deep(cond, out);
            collect_assigned_vars_stmt_deep(then_branch, out);
            if let Some(el) = else_branch {
                collect_assigned_vars_stmt_deep(el, out);
            }
        }
        StmtKind::Match { subject, arms } => {
            collect_assigned_vars_expr_deep(subject, out);
            for a in arms {
                collect_assigned_vars_expr_deep(&a.selector, out);
                collect_assigned_vars_stmt_deep(&a.body, out);
            }
        }
        StmtKind::Impl(imp) => {
            collect_assigned_vars_expr_deep(&imp.trait_expr, out);
            collect_assigned_vars_expr_deep(&imp.target_expr, out);
            for e in &imp.entries {
                collect_assigned_vars_expr_deep(&e.value, out);
            }
        }
    }
}

fn collect_assigned_vars_expr_deep(expr: &Expr, out: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Ident(_)
        | ExprKind::LabelSet(_)
        | ExprKind::IntLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::EnumDef { .. }
        | ExprKind::Continue { .. }
        | ExprKind::Lambda { .. }
        | ExprKind::Signature { .. }
        | ExprKind::PredicateSet { .. }
        | ExprKind::ShapeExpr { .. }
        | ExprKind::StructDef { .. }
        | ExprKind::TraitDef(_)
        | ExprKind::Mutual(_) => {}
        ExprKind::Unary { expr: inner, .. }
        | ExprKind::Member { object: inner, .. }
        | ExprKind::Return { value: Some(inner) }
        | ExprKind::Break {
            value: Some(inner), ..
        } => collect_assigned_vars_expr_deep(inner, out),
        ExprKind::Return { value: None } | ExprKind::Break { value: None, .. } => {}
        ExprKind::Binary { left, right, .. } => {
            collect_assigned_vars_expr_deep(left, out);
            collect_assigned_vars_expr_deep(right, out);
        }
        ExprKind::Index { object, index } => {
            collect_assigned_vars_expr_deep(object, out);
            collect_assigned_vars_expr_deep(index, out);
        }
        ExprKind::Call { callee, args } => {
            collect_assigned_vars_expr_deep(callee, out);
            match args {
                CallArgs::Empty => {}
                CallArgs::Single(e) => collect_assigned_vars_expr_deep(e, out),
                CallArgs::Named(fields) => {
                    for f in fields {
                        collect_assigned_vars_expr_deep(&f.value, out);
                    }
                }
                CallArgs::LeadingUnnamed { first, named } => {
                    collect_assigned_vars_expr_deep(first, out);
                    for f in named {
                        collect_assigned_vars_expr_deep(&f.value, out);
                    }
                }
                CallArgs::Spread { base, overrides } => {
                    collect_assigned_vars_expr_deep(base, out);
                    for f in overrides {
                        collect_assigned_vars_expr_deep(&f.value, out);
                    }
                }
            }
        }
        ExprKind::Pipe {
            lhs, callee, named, ..
        } => {
            collect_assigned_vars_expr_deep(lhs, out);
            collect_assigned_vars_expr_deep(callee, out);
            for f in named {
                collect_assigned_vars_expr_deep(&f.value, out);
            }
        }
        ExprKind::EnumeratedSet(items)
        | ExprKind::TupleLit(items)
        | ExprKind::TupleShapeExpr(items) => {
            for item in items {
                collect_assigned_vars_expr_deep(item, out);
            }
        }
        ExprKind::RecordLit(fields) => {
            for f in fields {
                collect_assigned_vars_expr_deep(&f.value, out);
            }
        }
        ExprKind::RecordUpdate { base, overrides } => {
            collect_assigned_vars_expr_deep(base, out);
            for f in overrides {
                collect_assigned_vars_expr_deep(&f.value, out);
            }
        }
        ExprKind::DoBlock {
            constraint,
            entries,
            tail,
            ..
        } => {
            if let Some(c) = constraint {
                collect_assigned_vars_expr_deep(c, out);
            }
            for s in entries {
                collect_assigned_vars_stmt_deep(s, out);
            }
            if let Some(t) = tail {
                collect_assigned_vars_expr_deep(t, out);
            }
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_assigned_vars_expr_deep(cond, out);
            collect_assigned_vars_expr_deep(then_expr, out);
            collect_assigned_vars_expr_deep(else_expr, out);
        }
        ExprKind::MatchExpr { subject, arms } => {
            collect_assigned_vars_expr_deep(subject, out);
            for a in arms {
                collect_assigned_vars_expr_deep(&a.selector, out);
                collect_assigned_vars_expr_deep(&a.body, out);
            }
        }
    }
}

fn eval_lex_const(eval: &Evaluator, expr: &Expr, env: &LexEnv) -> Option<Value> {
    match &expr.kind {
        ExprKind::Ident(n) => {
            if let Some(b) = env.get(n) {
                if let Value::EnumeratedSet(es) = &b.refined {
                    if es.0.len() == 1 {
                        return Some(es.0[0].clone());
                    }
                }
                return None;
            }
            eval.env
                .get(n)
                .filter(|b| !b.is_mut)
                .map(|b| b.value.clone())
        }
        ExprKind::IntLit(digits) => ChirpInt::from_decimal_str(digits).ok().map(Value::Int),
        ExprKind::LabelSet(name) => Some(Value::LabelSet(Rc::new(LabelSet(name.clone())))),
        ExprKind::CharLit(c) => Some(Value::Char(crate::model::CodePoint::from_char(*c))),
        ExprKind::StringLit(s) => Some(Value::String(crate::model::ChirpString::from_str(s))),
        ExprKind::Member { object, field } => {
            let obj = eval_lex_const(eval, object, env)?;
            match obj {
                Value::Nature(Nature::Enum(ed)) => ed.symbols.contains(field).then(|| {
                    Value::EnumValue(Rc::new(EnumValue {
                        def: ed,
                        symbol: field.clone(),
                    }))
                }),
                Value::Record(r) => r.0.get(field).cloned(),
                Value::StructValue(sv) => sv.members.get(field).cloned(),
                _ => None,
            }
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: inner,
        } => match eval_lex_const(eval, inner, env)? {
            Value::Int(i) => Some(Value::Int(i.neg())),
            _ => None,
        },
        ExprKind::Unary {
            op: UnaryOp::Complement,
            expr: inner,
        } => {
            let s = eval_lex_const(eval, inner, env)?;
            sets::is_set(eval, &s).then(|| Value::ComposedSet(Rc::new(ComposedSet::Complement(s))))
        }
        ExprKind::Unary {
            op: UnaryOp::DerefSet,
            expr: inner,
        } => {
            let s = eval_lex_const(eval, inner, env)?;
            sets::is_set(eval, &s).then(|| Value::DerefSet(Rc::new(crate::model::set::DerefSet(s))))
        }
        ExprKind::Unary {
            op: UnaryOp::CmpEq,
            expr: inner,
        } => {
            let v = eval_lex_const(eval, inner, env)?;
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v]))))
        }
        ExprKind::Unary {
            op: UnaryOp::CmpNe,
            expr: inner,
        } => {
            let v = eval_lex_const(eval, inner, env)?;
            let single = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])));
            Some(Value::ComposedSet(Rc::new(ComposedSet::Complement(single))))
        }
        ExprKind::Unary {
            op: op @ (UnaryOp::CmpLt | UnaryOp::CmpLe | UnaryOp::CmpGt | UnaryOp::CmpGe),
            expr: inner,
        } => {
            let v = eval_lex_const(eval, inner, env)?;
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
            op: BinaryOp::RangeHalf | BinaryOp::RangeClosed,
            left,
            right,
        } => {
            let l = eval_lex_const(eval, left, env)?;
            let r = eval_lex_const(eval, right, env)?;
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
            let l = eval_lex_const(eval, left, env)?;
            let r = eval_lex_const(eval, right, env)?;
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
                vals.push(eval_lex_const(eval, item, env)?);
            }
            Some(Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(
                vals,
            ))))
        }
        ExprKind::Signature {
            params,
            param_predicate: None,
            result,
        } => {
            let mut fields = BTreeMap::new();
            for p in params {
                let c = match &p.constraint {
                    Some(ce) => {
                        let v = eval_lex_const(eval, ce, env)?;
                        if !sets::is_set(eval, &v) {
                            return None;
                        }
                        v
                    }
                    None => Value::UniversalSet,
                };
                fields.insert(p.name.clone(), c);
            }
            let res = match result {
                Some(re) => {
                    let v = eval_lex_const(eval, re, env)?;
                    if !sets::is_set(eval, &v) {
                        return None;
                    }
                    Some(v)
                }
                None => None,
            };
            Some(Value::Signature(Rc::new(Signature {
                input: Rc::new(Shape {
                    fields,
                    predicate: None,
                }),
                result: res,
            })))
        }
        _ => None,
    }
}

fn refine_lex_var(eval: &Evaluator, env: &mut LexEnv, var: &str, fact: Value) {
    let Some(mut b) = lookup_binding(eval, env, var) else {
        return;
    };
    b.refined = analysis::intersect_constraints(b.refined, fact);
    env.insert(var.to_string(), b);
}

fn refine_lex_condition(eval: &Evaluator, cond: &Expr, branch: bool, env: &mut LexEnv) {
    match &cond.kind {
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr: inner,
        } => refine_lex_condition(eval, inner, !branch, env),
        ExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } => {
            if branch {
                refine_lex_condition(eval, left, true, env);
                refine_lex_condition(eval, right, true, env);
            }
        }
        ExprKind::Binary {
            op: BinaryOp::Or,
            left,
            right,
        } => {
            if !branch {
                refine_lex_condition(eval, left, false, env);
                refine_lex_condition(eval, right, false, env);
            }
        }
        ExprKind::Binary {
            op: op @ (BinaryOp::In | BinaryOp::NotIn),
            left,
            right,
        } => {
            let effective_in = if *op == BinaryOp::In { branch } else { !branch };
            if let ExprKind::Ident(var) = &left.kind {
                if let Some(set_val) = eval_lex_const(eval, right, env) {
                    if sets::is_set(eval, &set_val)
                        && !analysis::constraint_depends_on_open_trait(eval, &set_val)
                    {
                        let fact = if effective_in {
                            set_val
                        } else {
                            Value::ComposedSet(Rc::new(ComposedSet::Complement(set_val)))
                        };
                        refine_lex_var(eval, env, var, fact);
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
            let pair = if let ExprKind::Ident(var) = &left.kind {
                eval_lex_const(eval, right, env).map(|cval| (var, cval))
            } else if let ExprKind::Ident(var) = &right.kind {
                eval_lex_const(eval, left, env).map(|cval| (var, cval))
            } else {
                None
            };
            if let Some((var, cval)) = pair {
                let single = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![cval])));
                let fact = if effective_eq {
                    single
                } else {
                    Value::ComposedSet(Rc::new(ComposedSet::Complement(single)))
                };
                refine_lex_var(eval, env, var, fact);
            }
        }
        _ => {}
    }
}

fn singleton_bool(v: &Value) -> Option<bool> {
    if let Value::EnumeratedSet(es) = v {
        if es.0.len() == 1 {
            if let Value::Bool(b) = es.0[0] {
                return Some(b);
            }
        }
    }
    None
}

fn is_empty_range(eval: &mut Evaluator, r: &Value) -> bool {
    if r.is_empty_enumerated_set() {
        return true;
    }
    matches!(
        sets::natures_in_set(eval, r, eval.config.proof_budget, None),
        Ok(Value::EnumeratedSet(es)) if es.0.is_empty()
    )
}

fn check_disjoint_natures(
    eval: &mut Evaluator,
    op: BinaryOp,
    lhs_range: &Value,
    rhs_range: &Value,
    span: Span,
) {
    if is_empty_range(eval, lhs_range) || is_empty_range(eval, rhs_range) {
        return;
    }

    match op {
        BinaryOp::Eq | BinaryOp::Ne => {
            let Ok(Value::EnumeratedSet(la)) =
                sets::natures_in_set(eval, lhs_range, eval.config.proof_budget, None)
            else {
                return;
            };
            let Ok(Value::EnumeratedSet(rb)) =
                sets::natures_in_set(eval, rhs_range, eval.config.proof_budget, None)
            else {
                return;
            };
            if la.0.is_empty() || rb.0.is_empty() {
                return;
            }
            if !la.0.iter().any(|a| rb.contains(a)) {
                let msg = if op == BinaryOp::Eq {
                    "comparison `==` between disjoint natures always yields `false`"
                } else {
                    "comparison `!=` between disjoint natures always yields `true`"
                };
                eval.emit_warning("analysis", "disjoint-natures", msg, Some(span));
            }
        }
        BinaryOp::In | BinaryOp::NotIn => {
            let Value::EnumeratedSet(rhs_sets) = rhs_range else {
                return;
            };
            if rhs_sets.0.is_empty() || !rhs_sets.0.iter().all(|s| sets::is_set(eval, s)) {
                return;
            }
            let mut target_natures: Vec<Value> = Vec::new();
            for s in &rhs_sets.0 {
                let Ok(Value::EnumeratedSet(ns)) =
                    sets::natures_in_set(eval, s, eval.config.proof_budget, None)
                else {
                    return;
                };
                for n in &ns.0 {
                    if !target_natures.iter().any(|existing| same(existing, n)) {
                        target_natures.push(n.clone());
                    }
                }
            }
            if !target_natures.is_empty() {
                let Ok(Value::EnumeratedSet(la)) =
                    sets::natures_in_set(eval, lhs_range, eval.config.proof_budget, None)
                else {
                    return;
                };
                if la.0.is_empty()
                    || la
                        .0
                        .iter()
                        .any(|a| target_natures.iter().any(|b| same(a, b)))
                {
                    return;
                }
            }
            let msg = if op == BinaryOp::In {
                "belonging test `∈` with disjoint natures can never yield `true`"
            } else {
                "non-belonging test `∉` with disjoint natures can never yield `false`"
            };
            eval.emit_warning("analysis", "disjoint-natures", msg, Some(span));
        }
        _ => {}
    }
}

fn pure_builtin_belongs(eval: &Evaluator, v: &Value, set: &Value, depth: usize) -> Option<bool> {
    if depth == 0 || analysis::constraint_depends_on_open_trait(eval, set) {
        return None;
    }
    match set {
        Value::UniversalSet => Some(true),
        Value::Nature(n) => Some(same_nature(&v.nature(), n)),
        Value::EnumeratedSet(es) => Some(es.contains(v)),
        Value::LabelSet(ls) => Some(matches!(v, Value::EnumValue(ev) if ev.symbol == ls.0)),
        Value::Trait(t) => Some(eval.registry.get_implementation(t, &v.nature()).is_some()),
        Value::RangeSet(rs) => {
            if let Some(lo) = &rs.lower {
                if !same_nature(&v.nature(), &lo.value.nature()) {
                    return Some(false);
                }
                let cmp = match (v, &lo.value) {
                    (Value::Int(a), Value::Int(b)) => a.cmp(b),
                    (Value::Char(a), Value::Char(b)) => a.0.cmp(&b.0),
                    (Value::String(a), Value::String(b)) => a.0.cmp(&b.0),
                    _ => return None,
                };
                if lo.inclusive {
                    if cmp == std::cmp::Ordering::Less {
                        return Some(false);
                    }
                } else if cmp != std::cmp::Ordering::Greater {
                    return Some(false);
                }
            }
            if let Some(hi) = &rs.upper {
                if !same_nature(&v.nature(), &hi.value.nature()) {
                    return Some(false);
                }
                let cmp = match (v, &hi.value) {
                    (Value::Int(a), Value::Int(b)) => a.cmp(b),
                    (Value::Char(a), Value::Char(b)) => a.0.cmp(&b.0),
                    (Value::String(a), Value::String(b)) => a.0.cmp(&b.0),
                    _ => return None,
                };
                if hi.inclusive {
                    if cmp == std::cmp::Ordering::Greater {
                        return Some(false);
                    }
                } else if cmp != std::cmp::Ordering::Less {
                    return Some(false);
                }
            }
            Some(true)
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Complement(inner) => {
                pure_builtin_belongs(eval, v, inner, depth - 1).map(|b| !b)
            }
            ComposedSet::Intersection(a, b) => match pure_builtin_belongs(eval, v, a, depth - 1) {
                Some(false) => Some(false),
                Some(true) => pure_builtin_belongs(eval, v, b, depth - 1),
                None => match pure_builtin_belongs(eval, v, b, depth - 1) {
                    Some(false) => Some(false),
                    _ => None,
                },
            },
            ComposedSet::Union(a, b) => match pure_builtin_belongs(eval, v, a, depth - 1) {
                Some(true) => Some(true),
                Some(false) => pure_builtin_belongs(eval, v, b, depth - 1),
                None => match pure_builtin_belongs(eval, v, b, depth - 1) {
                    Some(true) => Some(true),
                    _ => None,
                },
            },
        },
        _ => None,
    }
}

/// If `set` is provably non-empty and coextensive with `{v}` across every permitted extension
/// of the trait registry, returns `Some(v)`.
fn extract_singleton_value(eval: &mut Evaluator, set: &Value, depth: usize) -> Option<Value> {
    if depth == 0 || analysis::constraint_depends_on_open_trait(eval, set) {
        return None;
    }
    match set {
        Value::EnumeratedSet(es) => (es.0.len() == 1).then(|| es.0[0].clone()),
        Value::Nature(Nature::Enum(ed)) if ed.symbols.len() == 1 => {
            let sym = ed.symbols.iter().next()?.clone();
            Some(Value::EnumValue(Rc::new(EnumValue {
                def: ed.clone(),
                symbol: sym,
            })))
        }
        Value::RangeSet(rs) => {
            let (Some(lo), Some(hi)) = (&rs.lower, &rs.upper) else {
                return None;
            };
            match (&lo.value, &hi.value) {
                (Value::Int(l), Value::Int(h)) => {
                    let one = ChirpInt::from_i64(1);
                    let eff_lo = if lo.inclusive { l.clone() } else { l.add(&one) };
                    let eff_hi = if hi.inclusive { h.clone() } else { h.sub(&one) };
                    (eff_lo == eff_hi).then(|| Value::Int(eff_lo))
                }
                (Value::Char(l), Value::Char(h)) => {
                    let eff_lo = if lo.inclusive {
                        l.0
                    } else {
                        l.0.checked_add(1)?
                    };
                    let eff_hi = if hi.inclusive {
                        h.0
                    } else {
                        h.0.checked_sub(1)?
                    };
                    (eff_lo == eff_hi)
                        .then(|| char::from_u32(eff_lo).map(crate::model::CodePoint::from_char))
                        .flatten()
                        .map(Value::Char)
                }
                _ => None,
            }
        }
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Intersection(a, b) => {
                if let Some(va) = extract_singleton_value(eval, a, depth - 1) {
                    if pure_builtin_belongs(eval, &va, b, depth - 1) == Some(true) {
                        return Some(va);
                    }
                }
                if let Some(vb) = extract_singleton_value(eval, b, depth - 1) {
                    if pure_builtin_belongs(eval, &vb, a, depth - 1) == Some(true) {
                        return Some(vb);
                    }
                }
                if let Value::EnumeratedSet(es) = a {
                    let mut kept = Vec::new();
                    for elem in &es.0 {
                        match pure_builtin_belongs(eval, elem, b, depth - 1) {
                            Some(true) => kept.push(elem.clone()),
                            Some(false) => {}
                            None => return None,
                        }
                    }
                    if kept.len() == 1 {
                        return Some(kept.remove(0));
                    }
                }
                if let Value::EnumeratedSet(es) = b {
                    let mut kept = Vec::new();
                    for elem in &es.0 {
                        match pure_builtin_belongs(eval, elem, a, depth - 1) {
                            Some(true) => kept.push(elem.clone()),
                            Some(false) => {}
                            None => return None,
                        }
                    }
                    if kept.len() == 1 {
                        return Some(kept.remove(0));
                    }
                }
                None
            }
            ComposedSet::Union(a, b) => {
                if is_empty_range(eval, a) {
                    return extract_singleton_value(eval, b, depth - 1);
                }
                if is_empty_range(eval, b) {
                    return extract_singleton_value(eval, a, depth - 1);
                }
                if let (Some(va), Some(vb)) = (
                    extract_singleton_value(eval, a, depth - 1),
                    extract_singleton_value(eval, b, depth - 1),
                ) {
                    if same(&va, &vb) {
                        return Some(va);
                    }
                }
                None
            }
            ComposedSet::Complement(_) => None,
        },
        _ => None,
    }
}

fn check_singleton_mut_constraint(
    eval: &mut Evaluator,
    name: &str,
    init_range: &Value,
    span: Span,
) {
    if is_empty_range(eval, init_range) {
        return;
    }
    if let Some(val) = extract_singleton_value(eval, init_range, 16) {
        let msg = format!(
            "mutable binding `{name}` infers singleton constraint `{{{val}}}` and cannot be reassigned to any other value; add an explicit constraint annotation"
        );
        eval.emit_warning("analysis", "singleton-mut-constraint", msg, Some(span));
    }
}

/// Analyzes `stmt` in `env` for diagnostic warnings and returns `true` if the statement
/// is established to diverge (making following statements in the same block unreachable).
fn analyze_stmt(eval: &mut Evaluator, stmt: &Stmt, env: &mut LexEnv, depth: usize) -> bool {
    if depth == 0 {
        return false;
    }
    match &stmt.kind {
        StmtKind::Expr(e) => {
            let r = analyze_expr(eval, e, env, depth - 1);
            analysis::stmt_always_diverges(stmt) || is_empty_range(eval, &r)
        }
        StmtKind::Let {
            modifiers,
            name,
            constraint,
            init,
        } => {
            let c_val = constraint.as_ref().and_then(|c_expr| {
                let _ = analyze_expr(eval, c_expr, env, depth - 1);
                eval_lex_const(eval, c_expr, env).filter(|v| sets::is_set(eval, v))
            });
            let init_range = analyze_expr(eval, init, env, depth - 1);
            if modifiers.is_mut && constraint.is_none() {
                check_singleton_mut_constraint(eval, name, &init_range, stmt.span);
            }
            let declared = c_val.unwrap_or_else(|| init_range.clone());
            env.insert(
                name.clone(),
                LexBinding {
                    declared: declared.clone(),
                    refined: declared,
                },
            );
            is_empty_range(eval, &init_range)
        }
        StmtKind::LetDestructure { items, init, .. } => {
            let init_range = analyze_expr(eval, init, env, depth - 1);
            for item in items {
                let c_val = item.constraint.as_ref().and_then(|c_expr| {
                    let _ = analyze_expr(eval, c_expr, env, depth - 1);
                    eval_lex_const(eval, c_expr, env).filter(|v| sets::is_set(eval, v))
                });
                let declared = c_val.unwrap_or(Value::UniversalSet);
                env.insert(
                    item.local.clone(),
                    LexBinding {
                        declared: declared.clone(),
                        refined: declared,
                    },
                );
            }
            is_empty_range(eval, &init_range)
        }
        StmtKind::Assign { target, value, .. } => {
            let _ = analyze_expr(eval, value, env, depth - 1);
            invalidate_vars(eval, env, std::slice::from_ref(target));
            false
        }
        StmtKind::Block { entries, .. } => {
            let mut inner = env.clone();
            let mut unreachable = false;
            for s in entries {
                if unreachable {
                    break;
                }
                if analyze_stmt(eval, s, &mut inner, depth - 1) {
                    unreachable = true;
                }
            }
            let mut assigned = Vec::new();
            for s in entries {
                collect_assigned_vars_stmt_deep(s, &mut assigned);
            }
            invalidate_vars(eval, env, &assigned);
            analysis::stmt_always_diverges(stmt)
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let cond_range = analyze_expr(eval, cond, env, depth - 1);
            let known = singleton_bool(&cond_range);
            let mut then_div = false;
            let mut else_div = false;

            if known != Some(false) {
                let mut then_env = env.clone();
                refine_lex_condition(eval, cond, true, &mut then_env);
                then_div = analyze_stmt(eval, then_branch, &mut then_env, depth - 1);
            }
            if let Some(el) = else_branch {
                if known != Some(true) {
                    let mut else_env = env.clone();
                    refine_lex_condition(eval, cond, false, &mut else_env);
                    else_div = analyze_stmt(eval, el, &mut else_env, depth - 1);
                }
            }

            let mut assigned = Vec::new();
            if known != Some(false) {
                collect_assigned_vars_stmt_deep(then_branch, &mut assigned);
            }
            if let Some(el) = else_branch {
                if known != Some(true) {
                    collect_assigned_vars_stmt_deep(el, &mut assigned);
                }
            }
            invalidate_vars(eval, env, &assigned);

            if else_branch.is_none() && then_div {
                refine_lex_condition(eval, cond, false, env);
            } else if else_branch.is_some() && !then_div && else_div {
                refine_lex_condition(eval, cond, true, env);
            }

            else_branch.is_some() && then_div && else_div
        }
        StmtKind::While { cond, body, .. } => {
            let mut assigned = Vec::new();
            collect_assigned_vars_expr_deep(cond, &mut assigned);
            collect_assigned_vars_stmt_deep(body, &mut assigned);
            invalidate_vars(eval, env, &assigned);

            let cond_range = analyze_expr(eval, cond, env, depth - 1);
            if singleton_bool(&cond_range) != Some(false) {
                let mut body_env = env.clone();
                refine_lex_condition(eval, cond, true, &mut body_env);
                let _ = analyze_stmt(eval, body, &mut body_env, depth - 1);
            }
            invalidate_vars(eval, env, &assigned);
            false
        }
        StmtKind::For {
            var, source, body, ..
        } => {
            let src_range = analyze_expr(eval, source, env, depth - 1);
            let mut assigned = Vec::new();
            collect_assigned_vars_stmt_deep(body, &mut assigned);
            invalidate_vars(eval, env, &assigned);

            let elem_c = match &src_range {
                Value::EnumeratedSet(es) if es.0.len() == 1 && sets::is_set(eval, &es.0[0]) => {
                    es.0[0].clone()
                }
                _ => Value::UniversalSet,
            };
            if !is_empty_range(eval, &elem_c) {
                let mut body_env = env.clone();
                body_env.insert(
                    var.clone(),
                    LexBinding {
                        declared: elem_c.clone(),
                        refined: elem_c,
                    },
                );
                let _ = analyze_stmt(eval, body, &mut body_env, depth - 1);
            }
            invalidate_vars(eval, env, &assigned);
            false
        }
        StmtKind::Impl(imp) => {
            let _ = analyze_expr(eval, &imp.trait_expr, env, depth - 1);
            let _ = analyze_expr(eval, &imp.target_expr, env, depth - 1);
            for e in &imp.entries {
                let _ = analyze_expr(eval, &e.value, env, depth - 1);
            }
            false
        }
        StmtKind::Match { subject, arms } => {
            let _ = analyze_expr(eval, subject, env, depth - 1);
            let subj_var = match &subject.kind {
                ExprKind::Ident(v) => Some(v.clone()),
                _ => None,
            };
            let mut arm_env = env.clone();
            let mut all_div = !arms.is_empty();
            for arm in arms {
                let _ = analyze_expr(eval, &arm.selector, env, depth - 1);
                let mut body_env = arm_env.clone();
                let sel_val = eval_lex_const(eval, &arm.selector, env).filter(|s| {
                    sets::is_set(eval, s) && !analysis::constraint_depends_on_open_trait(eval, s)
                });
                if let (Some(v), Some(s)) = (&subj_var, &sel_val) {
                    refine_lex_var(eval, &mut body_env, v, s.clone());
                }
                let div = analyze_stmt(eval, &arm.body, &mut body_env, depth - 1);
                all_div &= div;
                if let (Some(v), Some(s)) = (&subj_var, sel_val) {
                    let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(s)));
                    refine_lex_var(eval, &mut arm_env, v, comp);
                }
            }
            let mut assigned = Vec::new();
            for arm in arms {
                collect_assigned_vars_stmt_deep(&arm.body, &mut assigned);
            }
            invalidate_vars(eval, env, &assigned);
            all_div
        }
    }
}

fn analyze_predicate_clause(
    eval: &mut Evaluator,
    clause: &PredicateClause,
    bindings: &[(String, Value)],
    outer_env: &LexEnv,
    depth: usize,
) {
    let mut pred_env = outer_env.clone();
    for (name, c) in bindings {
        pred_env.insert(
            name.clone(),
            LexBinding {
                declared: c.clone(),
                refined: c.clone(),
            },
        );
    }
    let _ = analyze_expr(eval, &clause.expr, &mut pred_env, depth - 1);
}

fn analyze_expr(eval: &mut Evaluator, expr: &Expr, env: &mut LexEnv, depth: usize) -> Value {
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
        ExprKind::Ident(name) => lookup_binding(eval, env, name)
            .map(|b| b.refined)
            .unwrap_or(Value::UniversalSet),
        ExprKind::EnumDef { .. } => Value::Nature(Nature::Nature),
        ExprKind::Unary { op, expr: inner } => {
            let inner_r = analyze_expr(eval, inner, env, depth - 1);
            match op {
                UnaryOp::Neg => {
                    if let Value::EnumeratedSet(es) = &inner_r {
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
                UnaryOp::Complement => {
                    if let Some(v) = eval_lex_const(eval, expr, env) {
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])));
                    }
                    Value::Nature(Nature::ComposedSet)
                }
                UnaryOp::DerefSet => {
                    if let Some(v) = eval_lex_const(eval, expr, env) {
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])));
                    }
                    Value::Nature(Nature::DerefSet)
                }
                UnaryOp::Deref => Value::UniversalSet,
                UnaryOp::CmpEq => {
                    if let Value::EnumeratedSet(es) = &inner_r {
                        if es.0.len() == 1 {
                            return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![es.0[0].clone()]))),
                            ])));
                        }
                    }
                    Value::Nature(Nature::EnumeratedSet)
                }
                UnaryOp::CmpNe => {
                    if let Value::EnumeratedSet(es) = &inner_r {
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
                    if let Some(v) = eval_lex_const(eval, expr, env) {
                        return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])));
                    }
                    Value::Nature(Nature::RangeSet)
                }
            }
        }
        ExprKind::Binary { op, left, right } => match op {
            BinaryOp::And => {
                let lr = analyze_expr(eval, left, env, depth - 1);
                if singleton_bool(&lr) != Some(false) {
                    let mut rhs_env = env.clone();
                    refine_lex_condition(eval, left, true, &mut rhs_env);
                    let _ = analyze_expr(eval, right, &mut rhs_env, depth - 1);
                    let mut assigned = Vec::new();
                    collect_assigned_vars_expr_deep(right, &mut assigned);
                    invalidate_vars(eval, env, &assigned);
                }
                Value::Nature(Nature::Bool)
            }
            BinaryOp::Or => {
                let lr = analyze_expr(eval, left, env, depth - 1);
                if singleton_bool(&lr) != Some(true) {
                    let mut rhs_env = env.clone();
                    refine_lex_condition(eval, left, false, &mut rhs_env);
                    let _ = analyze_expr(eval, right, &mut rhs_env, depth - 1);
                    let mut assigned = Vec::new();
                    collect_assigned_vars_expr_deep(right, &mut assigned);
                    invalidate_vars(eval, env, &assigned);
                }
                Value::Nature(Nature::Bool)
            }
            _ => {
                let lhs_r = analyze_expr(eval, left, env, depth - 1);
                let rhs_r = analyze_expr(eval, right, env, depth - 1);
                if matches!(
                    op,
                    BinaryOp::Eq | BinaryOp::Ne | BinaryOp::In | BinaryOp::NotIn
                ) {
                    check_disjoint_natures(eval, *op, &lhs_r, &rhs_r, expr.span);
                }
                match op {
                    BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::In
                    | BinaryOp::NotIn
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
                    | BinaryOp::SubsetEq
                    | BinaryOp::Subset => Value::Nature(Nature::Bool),
                    BinaryOp::Union | BinaryOp::Intersect | BinaryOp::Diff => {
                        if let Some(v) = eval_lex_const(eval, expr, env) {
                            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])))
                        } else {
                            Value::Nature(Nature::ComposedSet)
                        }
                    }
                    BinaryOp::RangeHalf | BinaryOp::RangeClosed => {
                        if let Some(v) = eval_lex_const(eval, expr, env) {
                            Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![v])))
                        } else {
                            Value::Nature(Nature::RangeSet)
                        }
                    }
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod => {
                        if matches!(
                            (&lhs_r, &rhs_r),
                            (Value::Nature(Nature::Int), Value::Nature(Nature::Int))
                        ) {
                            Value::Nature(Nature::Int)
                        } else {
                            Value::UniversalSet
                        }
                    }
                    BinaryOp::And | BinaryOp::Or => unreachable!(),
                }
            }
        },
        ExprKind::Member { object, field } => {
            let obj_r = analyze_expr(eval, object, env, depth - 1);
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
                        Value::Nature(Nature::Struct(sd)) => {
                            if let Some(sh) = sd.try_shape() {
                                if let Some(fc) = sh.fields.get(field) {
                                    return fc.clone();
                                }
                            }
                        }
                        Value::Nature(Nature::Enum(ed)) => {
                            if ed.symbols.contains(field) {
                                return Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
                                    Value::EnumValue(Rc::new(EnumValue {
                                        def: ed.clone(),
                                        symbol: field.clone(),
                                    })),
                                ])));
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
            if let Value::Shape(sh) = &obj_r {
                if let Some(fc) = sh.fields.get(field) {
                    return fc.clone();
                }
            }
            Value::UniversalSet
        }
        ExprKind::Index { object, index } => {
            let _ = analyze_expr(eval, object, env, depth - 1);
            let _ = analyze_expr(eval, index, env, depth - 1);
            Value::UniversalSet
        }
        ExprKind::Call { callee, args } => {
            let callee_r = analyze_expr(eval, callee, env, depth - 1);
            match args {
                CallArgs::Empty => {}
                CallArgs::Single(e) => {
                    let _ = analyze_expr(eval, e, env, depth - 1);
                }
                CallArgs::Named(fields) => {
                    for f in fields {
                        let _ = analyze_expr(eval, &f.value, env, depth - 1);
                    }
                }
                CallArgs::LeadingUnnamed { first, named } => {
                    let _ = analyze_expr(eval, first, env, depth - 1);
                    for f in named {
                        let _ = analyze_expr(eval, &f.value, env, depth - 1);
                    }
                }
                CallArgs::Spread { base, overrides } => {
                    let _ = analyze_expr(eval, base, env, depth - 1);
                    for f in overrides {
                        let _ = analyze_expr(eval, &f.value, env, depth - 1);
                    }
                }
            }
            match &callee_r {
                Value::Signature(sig) => {
                    if let Some(res) = &sig.result {
                        return res.clone();
                    }
                }
                Value::EnumeratedSet(es) if es.0.len() == 1 => match &es.0[0] {
                    Value::Computation(c) => {
                        if let Computation::UserLambda {
                            result_constraint: Some(rc),
                            ..
                        } = c.as_ref()
                        {
                            return rc.as_ref().clone();
                        }
                        if let Ok(r) =
                            analysis::lambda_result_space(eval, c, &Value::UniversalSet, None)
                        {
                            return r;
                        }
                    }
                    Value::Nature(n) => return Value::Nature(n.clone()),
                    _ => {}
                },
                _ => {}
            }
            Value::UniversalSet
        }
        ExprKind::Pipe {
            lhs, callee, named, ..
        } => {
            let _ = analyze_expr(eval, lhs, env, depth - 1);
            let callee_r = analyze_expr(eval, callee, env, depth - 1);
            for f in named {
                let _ = analyze_expr(eval, &f.value, env, depth - 1);
            }
            match &callee_r {
                Value::Signature(sig) => {
                    if let Some(res) = &sig.result {
                        return res.clone();
                    }
                }
                Value::EnumeratedSet(es) if es.0.len() == 1 => match &es.0[0] {
                    Value::Computation(c) => {
                        if let Computation::UserLambda {
                            result_constraint: Some(rc),
                            ..
                        } = c.as_ref()
                        {
                            return rc.as_ref().clone();
                        }
                        if let Ok(r) =
                            analysis::lambda_result_space(eval, c, &Value::UniversalSet, None)
                        {
                            return r;
                        }
                    }
                    Value::Nature(n) => return Value::Nature(n.clone()),
                    _ => {}
                },
                _ => {}
            }
            Value::UniversalSet
        }
        ExprKind::EnumeratedSet(items) => {
            let mut singletons = Vec::new();
            let mut all_const = true;
            for item in items {
                let r = analyze_expr(eval, item, env, depth - 1);
                if all_const {
                    if let Value::EnumeratedSet(es) = r {
                        if es.0.len() == 1 {
                            singletons.push(es.0[0].clone());
                            continue;
                        }
                    }
                    all_const = false;
                }
            }
            if all_const {
                Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::EnumeratedSet(Rc::new(
                    EnumeratedSet::from_values(singletons),
                ))])))
            } else {
                Value::Nature(Nature::EnumeratedSet)
            }
        }
        ExprKind::RecordLit(fields) => {
            for f in fields {
                let _ = analyze_expr(eval, &f.value, env, depth - 1);
            }
            Value::Nature(Nature::Record)
        }
        ExprKind::RecordUpdate { base, overrides } => {
            let _ = analyze_expr(eval, base, env, depth - 1);
            for f in overrides {
                let _ = analyze_expr(eval, &f.value, env, depth - 1);
            }
            Value::Nature(Nature::Record)
        }
        ExprKind::TupleLit(items) => {
            for item in items {
                let _ = analyze_expr(eval, item, env, depth - 1);
            }
            Value::Nature(Nature::Tuple(items.len()))
        }
        ExprKind::TupleShapeExpr(items) => {
            for item in items {
                let _ = analyze_expr(eval, item, env, depth - 1);
            }
            Value::Nature(Nature::TupleShape)
        }
        ExprKind::PredicateSet {
            var,
            domain,
            predicate,
        } => {
            let dom_val = domain
                .as_ref()
                .and_then(|d| {
                    let _ = analyze_expr(eval, d, env, depth - 1);
                    eval_lex_const(eval, d, env).filter(|v| sets::is_set(eval, v))
                })
                .unwrap_or(Value::UniversalSet);
            analyze_predicate_clause(eval, predicate, &[(var.clone(), dom_val)], env, depth);
            Value::Nature(Nature::PredicateSet)
        }
        ExprKind::ShapeExpr { fields, predicate } => {
            let mut field_bindings = Vec::with_capacity(fields.len());
            for f in fields {
                let _ = analyze_expr(eval, &f.constraint, env, depth - 1);
                let fc = eval_lex_const(eval, &f.constraint, env)
                    .filter(|v| sets::is_set(eval, v))
                    .unwrap_or(Value::UniversalSet);
                field_bindings.push((f.name.clone(), fc));
            }
            if let Some(pred) = predicate {
                analyze_predicate_clause(eval, pred, &field_bindings, env, depth);
            }
            Value::Nature(Nature::Shape)
        }
        ExprKind::StructDef {
            slots, predicate, ..
        } => {
            let mut slot_bindings = Vec::with_capacity(slots.len());
            for s in slots {
                let _ = analyze_expr(eval, &s.constraint, env, depth - 1);
                let sc = eval_lex_const(eval, &s.constraint, env)
                    .filter(|v| sets::is_set(eval, v))
                    .unwrap_or(Value::UniversalSet);
                if let Some(def) = &s.default {
                    let _ = analyze_expr(eval, def, env, depth - 1);
                }
                slot_bindings.push((s.name.clone(), sc));
            }
            if let Some(pred) = predicate {
                analyze_predicate_clause(eval, pred, &slot_bindings, env, depth);
            }
            Value::Nature(Nature::Nature)
        }
        ExprKind::Mutual(m) => {
            let mut inner_env = env.clone();
            for e in &m.entries {
                inner_env.insert(
                    e.name.clone(),
                    LexBinding {
                        declared: Value::UniversalSet,
                        refined: Value::UniversalSet,
                    },
                );
            }
            for e in &m.entries {
                if let Some(c) = &e.constraint {
                    let _ = analyze_expr(eval, c, &mut inner_env, depth - 1);
                }
                let _ = analyze_expr(eval, &e.value, &mut inner_env, depth - 1);
            }
            Value::Nature(Nature::Record)
        }
        ExprKind::TraitDef(td) => {
            let mut inner_env = env.clone();
            inner_env.insert(
                td.self_param.clone(),
                LexBinding {
                    declared: Value::Nature(Nature::Nature),
                    refined: Value::Nature(Nature::Nature),
                },
            );
            let mut slot_bindings = Vec::with_capacity(td.slots.len());
            for s in &td.slots {
                let _ = analyze_expr(eval, &s.constraint, &mut inner_env, depth - 1);
                let sc = eval_lex_const(eval, &s.constraint, &inner_env)
                    .filter(|v| sets::is_set(eval, v))
                    .unwrap_or(Value::UniversalSet);
                if let Some(def) = &s.default {
                    let _ = analyze_expr(eval, def, &mut inner_env, depth - 1);
                }
                slot_bindings.push((s.name.clone(), sc));
            }
            if let Some(pred) = &td.predicate {
                analyze_predicate_clause(eval, pred, &slot_bindings, &mut inner_env, depth);
            }
            Value::Nature(Nature::Trait)
        }
        ExprKind::Lambda {
            params,
            param_predicate,
            result_constraint,
            body,
            ..
        } => {
            let mut param_bindings = Vec::with_capacity(params.len());
            for p in params {
                let pc = p
                    .constraint
                    .as_ref()
                    .and_then(|c| {
                        let _ = analyze_expr(eval, c, env, depth - 1);
                        eval_lex_const(eval, c, env).filter(|v| sets::is_set(eval, v))
                    })
                    .unwrap_or(Value::UniversalSet);
                if let Some(def) = &p.default {
                    let _ = analyze_expr(eval, def, env, depth - 1);
                }
                param_bindings.push((p.name.clone(), pc));
            }
            if let Some(pred) = param_predicate {
                analyze_predicate_clause(eval, pred, &param_bindings, env, depth);
            }
            if let Some(rc) = result_constraint {
                let _ = analyze_expr(eval, rc, env, depth - 1);
            }
            let mut body_env = env.clone();
            for (name, c) in param_bindings {
                body_env.insert(
                    name,
                    LexBinding {
                        declared: c.clone(),
                        refined: c,
                    },
                );
            }
            let _ = analyze_stmt(eval, body, &mut body_env, depth - 1);
            Value::Nature(Nature::Computation)
        }
        ExprKind::Signature {
            params,
            param_predicate,
            result,
        } => {
            let mut param_bindings = Vec::with_capacity(params.len());
            for p in params {
                let pc = p
                    .constraint
                    .as_ref()
                    .and_then(|c| {
                        let _ = analyze_expr(eval, c, env, depth - 1);
                        eval_lex_const(eval, c, env).filter(|v| sets::is_set(eval, v))
                    })
                    .unwrap_or(Value::UniversalSet);
                param_bindings.push((p.name.clone(), pc));
            }
            if let Some(pred) = param_predicate {
                analyze_predicate_clause(eval, pred, &param_bindings, env, depth);
            }
            if let Some(r) = result {
                let _ = analyze_expr(eval, r, env, depth - 1);
            }
            Value::Nature(Nature::Signature)
        }
        ExprKind::DoBlock {
            constraint,
            entries,
            tail,
            ..
        } => {
            if let Some(c) = constraint {
                let _ = analyze_expr(eval, c, env, depth - 1);
            }
            let mut inner = env.clone();
            let mut unreachable = false;
            for s in entries {
                if unreachable {
                    break;
                }
                if analyze_stmt(eval, s, &mut inner, depth - 1) {
                    unreachable = true;
                }
            }
            let out = if !unreachable {
                if let Some(t) = tail {
                    analyze_expr(eval, t, &mut inner, depth - 1)
                } else {
                    Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
                }
            } else {
                Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
            };
            let mut assigned = Vec::new();
            for s in entries {
                collect_assigned_vars_stmt_deep(s, &mut assigned);
            }
            if let Some(t) = tail {
                collect_assigned_vars_expr_deep(t, &mut assigned);
            }
            invalidate_vars(eval, env, &assigned);
            out
        }
        ExprKind::Return { value } | ExprKind::Break { value, .. } => {
            if let Some(v) = value {
                let _ = analyze_expr(eval, v, env, depth - 1);
            }
            Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
        }
        ExprKind::Continue { .. } => Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())),
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let cond_range = analyze_expr(eval, cond, env, depth - 1);
            let known = singleton_bool(&cond_range);
            let then_r = if known != Some(false) {
                let mut then_env = env.clone();
                refine_lex_condition(eval, cond, true, &mut then_env);
                analyze_expr(eval, then_expr, &mut then_env, depth - 1)
            } else {
                Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
            };
            let else_r = if known != Some(true) {
                let mut else_env = env.clone();
                refine_lex_condition(eval, cond, false, &mut else_env);
                analyze_expr(eval, else_expr, &mut else_env, depth - 1)
            } else {
                Value::EnumeratedSet(Rc::new(EnumeratedSet::empty()))
            };
            let mut assigned = Vec::new();
            if known != Some(false) {
                collect_assigned_vars_expr_deep(then_expr, &mut assigned);
            }
            if known != Some(true) {
                collect_assigned_vars_expr_deep(else_expr, &mut assigned);
            }
            invalidate_vars(eval, env, &assigned);
            analysis::union_ranges(then_r, else_r)
        }
        ExprKind::MatchExpr { subject, arms } => {
            let _ = analyze_expr(eval, subject, env, depth - 1);
            let subj_var = match &subject.kind {
                ExprKind::Ident(v) => Some(v.clone()),
                _ => None,
            };
            let mut arm_env = env.clone();
            let mut acc: Option<Value> = None;
            for arm in arms {
                let _ = analyze_expr(eval, &arm.selector, env, depth - 1);
                let mut body_env = arm_env.clone();
                let sel_val = eval_lex_const(eval, &arm.selector, env).filter(|s| {
                    sets::is_set(eval, s) && !analysis::constraint_depends_on_open_trait(eval, s)
                });
                if let (Some(v), Some(s)) = (&subj_var, &sel_val) {
                    refine_lex_var(eval, &mut body_env, v, s.clone());
                }
                let r = analyze_expr(eval, &arm.body, &mut body_env, depth - 1);
                acc = Some(match acc {
                    None => r,
                    Some(prev) => analysis::union_ranges(prev, r),
                });
                if let (Some(v), Some(s)) = (&subj_var, sel_val) {
                    let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(s)));
                    refine_lex_var(eval, &mut arm_env, v, comp);
                }
            }
            let mut assigned = Vec::new();
            for arm in arms {
                collect_assigned_vars_expr_deep(&arm.body, &mut assigned);
            }
            invalidate_vars(eval, env, &assigned);
            acc.unwrap_or_else(|| Value::EnumeratedSet(Rc::new(EnumeratedSet::empty())))
        }
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::call::{self, ResolvedCallArgs};
use crate::eval::env::Binding;
use crate::eval::stability::StabilityMode;
use crate::eval::{sets, Completion, EvalResult, Evaluator, Signal};
use crate::model::{
    same, same_nature, CallableSet, ChirpInt, ChirpString, CodePoint, ComposedSet, EnumDef,
    EnumValue, EnumeratedSet, Nature, PredicateSet, RangeKind, RangeSet, Record, Shape,
    StructDef, Value,
};
use crate::syntax::ast::{
    self, BinaryOp, CallArgs, Expr, ExprKind, MatchSelector, PredicateClause, Stmt, StmtKind,
    UnaryOp,
};

impl Evaluator {
    pub fn eval_value(&mut self, expr: &Expr) -> Result<Value, Signal> {
        match self.eval_expr(expr)? {
            Completion::Value(v) => Ok(v),
            Completion::NoValue => Err(self.trap_error(
                "expression in value context completed normally without yielding a value",
                Some(expr.span),
            )),
        }
    }

    pub fn eval_stmt(&mut self, stmt: &Stmt) -> EvalResult {
        match &stmt.kind {
            StmtKind::Let {
                modifiers,
                name,
                constraint,
                init,
            } => {
                let explicit_constraint = match constraint {
                    Some(c_expr) => {
                        let c_val = self.eval_value(c_expr)?;
                        sets::require_set(self, &c_val, Some(c_expr.span))?;
                        Some(c_val)
                    }
                    None => None,
                };
                let val = self.eval_value(init)?;
                let final_constraint = if let Some(c) = explicit_constraint {
                    let is_transient =
                        self.stability.mode() == StabilityMode::TransientPredicate;
                    if !is_transient {
                        self.stability.push(StabilityMode::Strict);
                    }
                    let ok = sets::belongs(self, &val, &c, Some(stmt.span));
                    if !is_transient {
                        let stab = self.stability.finish_strict(Some(stmt.span));
                        if !ok? {
                            return Err(self.trap_error(
                                format!(
                                    "value {val} does not belong to constraint {c} in `let {name}`"
                                ),
                                Some(init.span),
                            ));
                        }
                        stab?;
                    } else if !ok? {
                        return Err(self.trap_error(
                            format!(
                                "value {val} does not belong to constraint {c} in `let {name}`"
                            ),
                            Some(init.span),
                        ));
                    }
                    c
                } else {
                    Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![val.clone()])))
                };

                let binding = Binding {
                    value: val,
                    constraint: final_constraint,
                    is_mut: modifiers.is_mut,
                    is_final: modifiers.is_final,
                    is_pub: modifiers.is_pub,
                };
                self.env
                    .declare(name.clone(), binding, self.in_boot_mode, Some(stmt.span))?;
                Ok(Completion::NoValue)
            }
            StmtKind::Assign { target, value } => {
                let constraint = self
                    .env
                    .find_mut_constraint(target, Some(stmt.span))?;
                let val = self.eval_value(value)?;
                let is_transient =
                    self.stability.mode() == StabilityMode::TransientPredicate;
                if !is_transient {
                    self.stability.push(StabilityMode::Strict);
                }
                let ok = sets::belongs(self, &val, &constraint, Some(stmt.span));
                if !is_transient {
                    let stab = self.stability.finish_strict(Some(stmt.span));
                    if !ok? {
                        return Err(self.trap_error(
                            format!(
                                "reassigned value {val} does not belong to constraint {constraint} of `{target}`"
                            ),
                            Some(value.span),
                        ));
                    }
                    stab?;
                } else if !ok? {
                    return Err(self.trap_error(
                        format!(
                            "reassigned value {val} does not belong to constraint {constraint} of `{target}`"
                        ),
                        Some(value.span),
                    ));
                }
                self.env
                    .update_mut_value(target, val, Some(stmt.span))?;
                Ok(Completion::NoValue)
            }
            StmtKind::Break => Err(Signal::Break(stmt.span)),
            StmtKind::Continue => Err(Signal::Continue(stmt.span)),
            StmtKind::Expr(expr) => {
                // Statement context: evaluate and discard any yielded value.
                let _ = self.eval_expr(expr)?;
                Ok(Completion::NoValue)
            }
            StmtKind::Block { entries } => {
                self.env.push_block();
                let res = (|| -> EvalResult {
                    for s in entries {
                        let _ = self.eval_stmt(s)?;
                    }
                    Ok(Completion::NoValue)
                })();
                self.env.pop_block();
                res
            }
            StmtKind::While { cond, body } => {
                loop {
                    let cval = self.eval_value(cond)?;
                    if !sets::check_is_bool(self, &cval, Some(cond.span))? {
                        break;
                    }
                    self.env.push_block();
                    let step = self.eval_stmt(body);
                    self.env.pop_block();
                    match step {
                        Ok(_) => {}
                        Err(Signal::Continue(_)) => continue,
                        Err(Signal::Break(_)) => break,
                        Err(e @ Signal::Trap(_)) => return Err(e),
                    }
                }
                Ok(Completion::NoValue)
            }
            StmtKind::For { var, source, body } => {
                if var.starts_with('_') && !self.in_boot_mode {
                    return Err(self.trap_error(
                        format!("cannot define reserved underscore-prefixed loop variable `{var}` outside bootstrap"),
                        Some(stmt.span),
                    ));
                }
                if self.env.is_final_in_scope(var) {
                    return Err(self.trap_error(
                        format!("cannot shadow `final` binding `{var}` in `for` loop"),
                        Some(stmt.span),
                    ));
                }
                let src_val = self.eval_value(source)?;
                let mut iter = sets::make_set_iter(self, &src_val, Some(source.span))?;
                while let Some(item) = iter.next_item(self, Some(source.span))? {
                    self.env.push_block();
                    self.env.declare_internal(
                        var.clone(),
                        Binding {
                            value: item,
                            constraint: src_val.clone(),
                            is_mut: false,
                            is_final: false,
                            is_pub: false,
                        },
                    );
                    let step = self.eval_stmt(body);
                    self.env.pop_block();
                    match step {
                        Ok(_) => {}
                        Err(Signal::Continue(_)) => continue,
                        Err(Signal::Break(_)) => break,
                        Err(e @ Signal::Trap(_)) => return Err(e),
                    }
                }
                Ok(Completion::NoValue)
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let cval = self.eval_value(cond)?;
                if sets::check_is_bool(self, &cval, Some(cond.span))? {
                    self.env.push_block();
                    let r = self.eval_stmt(then_branch);
                    self.env.pop_block();
                    let _ = r?;
                } else if let Some(el) = else_branch {
                    self.env.push_block();
                    let r = self.eval_stmt(el);
                    self.env.pop_block();
                    let _ = r?;
                }
                Ok(Completion::NoValue)
            }
            StmtKind::Match { subject, arms } => {
                let subj = self.eval_value(subject)?;
                for arm in arms {
                    if self.eval_match_selector(&subj, &arm.selector, arm.span)? {
                        self.env.push_block();
                        let r = self.eval_stmt(&arm.body);
                        self.env.pop_block();
                        let _ = r?;
                        return Ok(Completion::NoValue);
                    }
                }
                Err(self.trap_error(
                    format!("non-exhaustive `match`: no arm matched value {subj}"),
                    Some(stmt.span),
                ))
            }
        }
    }

    /// Evaluates a lambda body statement, preserving its Completion (Value or NoValue).
    pub fn eval_lambda_body_stmt(&mut self, stmt: &Stmt) -> EvalResult {
        match &stmt.kind {
            StmtKind::Expr(expr) => self.eval_expr(expr),
            _ => self.eval_stmt(stmt),
        }
    }

    pub fn eval_expr(&mut self, expr: &Expr) -> EvalResult {
        match &expr.kind {
            ExprKind::Ident(name) => {
                let b = self.env.get(name).ok_or_else(|| {
                    self.trap_error(format!("undefined binding `{name}`"), Some(expr.span))
                })?;
                Ok(Completion::Value(b.value.clone()))
            }
            ExprKind::IntLit(digits) => {
                let n = ChirpInt::from_decimal_str(digits)
                    .map_err(|e| self.trap_error(e, Some(expr.span)))?;
                Ok(Completion::Value(Value::Int(n)))
            }
            ExprKind::CharLit(ch) => Ok(Completion::Value(Value::Char(CodePoint::from_char(*ch)))),
            ExprKind::StringLit(s) => {
                Ok(Completion::Value(Value::String(ChirpString::from_str(s))))
            }
            ExprKind::Unary { op, expr: inner } => {
                let val = self.eval_value(inner)?;
                match op {
                    UnaryOp::Neg => match val {
                        Value::Int(i) => Ok(Completion::Value(Value::Int(i.neg()))),
                        other => Err(self.trap_error(
                            format!("unary `-` requires an `int`, got {}", other.nature()),
                            Some(expr.span),
                        )),
                    },
                    UnaryOp::Not => {
                        let b = sets::check_is_bool(self, &val, Some(inner.span))?;
                        Ok(Completion::Value(Value::Bool(!b)))
                    }
                    UnaryOp::Complement => {
                        sets::require_set(self, &val, Some(inner.span))?;
                        Ok(Completion::Value(Value::ComposedSet(Rc::new(
                            ComposedSet::Complement(val),
                        ))))
                    }
                    UnaryOp::Deref => {
                        sets::require_set(self, &val, Some(inner.span))?;
                        Ok(Completion::Value(Value::DerefSet(Rc::new(
                            crate::model::set::DerefSet(val),
                        ))))
                    }
                }
            }
            ExprKind::Binary { op, left, right } => self.eval_binary(*op, left, right, expr.span),
            ExprKind::Member { object, field } => {
                let obj = self.eval_value(object)?;
                self.eval_member(&obj, field, expr.span).map(Completion::Value)
            }
            ExprKind::Index { object, index } => {
                let obj = self.eval_value(object)?;
                let idx_val = self.eval_value(index)?;
                let Value::Int(idx_int) = idx_val else {
                    return Err(self.trap_error(
                        format!("index must be an `int`, got {}", idx_val.nature()),
                        Some(index.span),
                    ));
                };
                let Some(idx) = idx_int.to_usize_checked() else {
                    return Err(self.trap_error(
                        format!("index {idx_int} out of bounds"),
                        Some(index.span),
                    ));
                };
                match &obj {
                    Value::List(items) => items
                        .get(idx)
                        .cloned()
                        .map(Completion::Value)
                        .ok_or_else(|| {
                            self.trap_error(
                                format!("index {idx} out of bounds for list of length {}", items.len()),
                                Some(expr.span),
                            )
                        }),
                    Value::String(s) => s
                        .get(idx)
                        .map(|cp| Completion::Value(Value::Char(cp)))
                        .ok_or_else(|| {
                            self.trap_error(
                                format!("index {idx} out of bounds for string of length {}", s.len()),
                                Some(expr.span),
                            )
                        }),
                    other => Err(self.trap_error(
                        format!("cannot index value of nature {}", other.nature()),
                        Some(expr.span),
                    )),
                }
            }
            ExprKind::Call { callee, args } => {
                let mut set_impl_for_br: Option<Rc<crate::model::StructValue>> = None;
                let callee_val = if let ExprKind::Member { object, field } = &callee.kind {
                    let obj_val = self.eval_value(object)?;
                    if field == "belongs_range" {
                        if let Value::StructValue(sv) = &obj_val {
                            if sv.members.contains_key("belongs")
                                && sv.members.contains_key("belongs_range")
                            {
                                set_impl_for_br = Some(sv.clone());
                            }
                        }
                    }
                    self.eval_member(&obj_val, field, callee.span)?
                } else {
                    self.eval_value(callee)?
                };
                let resolved = match args {
                    CallArgs::Empty => ResolvedCallArgs::Empty,
                    CallArgs::Single(e) => ResolvedCallArgs::SingleUnnamed(self.eval_value(e)?),
                    CallArgs::Named(fields) => {
                        let mut map = BTreeMap::new();
                        for f in fields {
                            if map.contains_key(&f.name) {
                                return Err(self.trap_error(
                                    format!("duplicate named argument `{}`", f.name),
                                    Some(f.span),
                                ));
                            }
                            let v = self.eval_value(&f.value)?;
                            map.insert(f.name.clone(), v);
                        }
                        ResolvedCallArgs::Named(map)
                    }
                };
                let res = call::call_callable(self, &callee_val, resolved.clone(), Some(expr.span))?;
                if let (
                    Some(sv),
                    Completion::Value(br_val),
                    ResolvedCallArgs::Named(arg_map),
                ) = (set_impl_for_br, &res, &resolved)
                {
                    if let (Some(self_arg), Some(cands_arg), Some(b_fn)) = (
                        arg_map.get("self"),
                        arg_map.get("candidates"),
                        sv.members.get("belongs"),
                    ) {
                        if sets::is_set(self, self_arg) {
                            let br = sets::BelongsRange::from_value(self, br_val, Some(expr.span))?;
                            sets::verify_belongs_range_obligation(
                                self,
                                self_arg,
                                cands_arg,
                                br,
                                b_fn,
                                Some(expr.span),
                            )?;
                        }
                    }
                }
                Ok(res)
            }
            ExprKind::EnumeratedSet(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for item in items {
                    vals.push(self.eval_value(item)?);
                }
                Ok(Completion::Value(Value::EnumeratedSet(Rc::new(
                    EnumeratedSet::from_values(vals),
                ))))
            }
            ExprKind::RecordLit(fields) => {
                let mut map = BTreeMap::new();
                for f in fields {
                    if map.contains_key(&f.name) {
                        return Err(self.trap_error(
                            format!("duplicate field `{}` in record literal", f.name),
                            Some(f.span),
                        ));
                    }
                    let v = self.eval_value(&f.value)?;
                    map.insert(f.name.clone(), v);
                }
                Ok(Completion::Value(Value::Record(Rc::new(Record(map)))))
            }
            ExprKind::PredicateSet {
                var,
                domain,
                predicate,
            } => {
                let dom_val = match domain {
                    Some(d) => {
                        let v = self.eval_value(d)?;
                        sets::require_set(self, &v, Some(d.span))?;
                        v
                    }
                    None => Value::UniversalSet,
                };
                let mut fields = BTreeMap::new();
                fields.insert(var.clone(), dom_val);
                let pred_comp = self.build_predicate_lambda(&fields, predicate)?;
                let shape = Rc::new(Shape {
                    fields,
                    predicate: Some(pred_comp),
                });
                Ok(Completion::Value(Value::PredicateSet(Rc::new(
                    PredicateSet { shape },
                ))))
            }
            ExprKind::ShapeExpr { fields, predicate } => {
                let mut map = BTreeMap::new();
                for f in fields {
                    if map.contains_key(&f.name) {
                        return Err(self.trap_error(
                            format!("duplicate field `{}` in shape", f.name),
                            Some(f.span),
                        ));
                    }
                    let c = self.eval_value(&f.constraint)?;
                    sets::require_set(self, &c, Some(f.constraint.span))?;
                    map.insert(f.name.clone(), c);
                }
                let pred_comp = match predicate {
                    Some(p) => Some(self.build_predicate_lambda(&map, p)?),
                    None => None,
                };
                Ok(Completion::Value(Value::Shape(Rc::new(Shape {
                    fields: map,
                    predicate: pred_comp,
                }))))
            }
            ExprKind::StructDef {
                origin,
                slots,
                predicate,
            } => {
                let mut field_map = BTreeMap::new();
                let mut defaults_map = BTreeMap::new();
                for s in slots {
                    if field_map.contains_key(&s.name) {
                        return Err(self.trap_error(
                            format!("duplicate slot `{}` in struct", s.name),
                            Some(s.span),
                        ));
                    }
                    let c = self.eval_value(&s.constraint)?;
                    sets::require_set(self, &c, Some(s.constraint.span))?;
                    if let Some(d_expr) = &s.default {
                        let d_val = self.eval_value(d_expr)?;
                        self.stability.push(StabilityMode::Strict);
                        let ok = sets::belongs(self, &d_val, &c, Some(d_expr.span));
                        let stab = self.stability.finish_strict(Some(d_expr.span));
                        if !ok? {
                            return Err(self.trap_error(
                                format!(
                                    "default value {d_val} for slot `{}` does not belong to its constraint {c}",
                                    s.name
                                ),
                                Some(d_expr.span),
                            ));
                        }
                        stab?;
                        defaults_map.insert(s.name.clone(), d_val);
                    }
                    field_map.insert(s.name.clone(), c);
                }
                let pred_comp = match predicate {
                    Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
                    None => None,
                };
                let shape = Rc::new(Shape {
                    fields: field_map,
                    predicate: pred_comp,
                });
                let def = Rc::new(StructDef {
                    origin: *origin,
                    shape,
                    defaults: Rc::new(Record(defaults_map)),
                });
                Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
            }
            ExprKind::EnumDef { origin, symbols } => {
                let mut set = BTreeSet::new();
                for sym in symbols {
                    if !set.insert(sym.clone()) {
                        return Err(self.trap_error(
                            format!("duplicate enum symbol `{sym}`"),
                            Some(expr.span),
                        ));
                    }
                }
                Ok(Completion::Value(Value::Nature(Nature::Enum(Rc::new(
                    EnumDef {
                        origin: *origin,
                        symbols: set,
                    },
                )))))
            }
            ExprKind::Lambda {
                origin,
                params,
                param_predicate,
                body,
                free_vars,
            } => {
                let mut field_map = BTreeMap::new();
                let mut defaults_map = BTreeMap::new();
                let mut param_names = Vec::with_capacity(params.len());
                for p in params {
                    if field_map.contains_key(&p.name) {
                        return Err(self.trap_error(
                            format!("duplicate parameter `{}` in lambda", p.name),
                            Some(p.span),
                        ));
                    }
                    let c = match &p.constraint {
                        Some(ce) => {
                            let cv = self.eval_value(ce)?;
                            sets::require_set(self, &cv, Some(ce.span))?;
                            cv
                        }
                        None => Value::UniversalSet,
                    };
                    if let Some(d_expr) = &p.default {
                        let d_val = self.eval_value(d_expr)?;
                        self.stability.push(StabilityMode::Strict);
                        let ok = sets::belongs(self, &d_val, &c, Some(d_expr.span));
                        let stab = self.stability.finish_strict(Some(d_expr.span));
                        if !ok? {
                            return Err(self.trap_error(
                                format!(
                                    "default value {d_val} for parameter `{}` does not belong to its constraint {c}",
                                    p.name
                                ),
                                Some(d_expr.span),
                            ));
                        }
                        stab?;
                        defaults_map.insert(p.name.clone(), d_val);
                    }
                    field_map.insert(p.name.clone(), c);
                    param_names.push(p.name.clone());
                }
                let pred_comp = match param_predicate {
                    Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
                    None => None,
                };
                let captures = self.capture_vars(free_vars, expr.span)?;
                let param_space = Rc::new(Shape {
                    fields: field_map,
                    predicate: pred_comp,
                });
                let comp = Rc::new(crate::model::Computation::UserLambda {
                    origin: *origin,
                    param_space,
                    param_defaults: Rc::new(Record(defaults_map)),
                    param_names,
                    captures,
                    body: Rc::new((**body).clone()),
                });
                Ok(Completion::Value(Value::Computation(comp)))
            }
            ExprKind::CallableSet {
                params,
                param_predicate,
                result,
            } => {
                let mut field_map = BTreeMap::new();
                for p in params {
                    if field_map.contains_key(&p.name) {
                        return Err(self.trap_error(
                            format!("duplicate parameter `{}` in callable set", p.name),
                            Some(p.span),
                        ));
                    }
                    let c = match &p.constraint {
                        Some(ce) => {
                            let cv = self.eval_value(ce)?;
                            sets::require_set(self, &cv, Some(ce.span))?;
                            cv
                        }
                        None => Value::UniversalSet,
                    };
                    field_map.insert(p.name.clone(), c);
                }
                let pred_comp = match param_predicate {
                    Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
                    None => None,
                };
                let res_val = match result {
                    Some(r_expr) => {
                        let rv = self.eval_value(r_expr)?;
                        sets::require_set(self, &rv, Some(r_expr.span))?;
                        Some(rv)
                    }
                    None => None,
                };
                Ok(Completion::Value(Value::CallableSet(Rc::new(
                    CallableSet {
                        input: Rc::new(Shape {
                            fields: field_map,
                            predicate: pred_comp,
                        }),
                        result: res_val,
                    },
                ))))
            }
            ExprKind::DoBlock { entries, tail } => {
                self.env.push_block();
                let res = (|| -> EvalResult {
                    for s in entries {
                        let _ = self.eval_stmt(s)?;
                    }
                    self.eval_expr(tail)
                })();
                self.env.pop_block();
                res
            }
            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let cval = self.eval_value(cond)?;
                self.env.push_block();
                let res = if sets::check_is_bool(self, &cval, Some(cond.span))? {
                    self.eval_expr(then_expr)
                } else {
                    self.eval_expr(else_expr)
                };
                self.env.pop_block();
                res
            }
            ExprKind::MatchExpr { subject, arms } => {
                let subj = self.eval_value(subject)?;
                for arm in arms {
                    if self.eval_match_selector(&subj, &arm.selector, arm.span)? {
                        self.env.push_block();
                        let res = self.eval_expr(&arm.body);
                        self.env.pop_block();
                        return res;
                    }
                }
                Err(self.trap_error(
                    format!("non-exhaustive `match`: no arm matched value {subj}"),
                    Some(expr.span),
                ))
            }
        }
    }

    fn capture_vars(
        &self,
        free_vars: &[String],
        span: Span,
    ) -> Result<Vec<(String, Value)>, Signal> {
        let mut out = Vec::with_capacity(free_vars.len());
        for name in free_vars {
            let b = self.env.get(name).ok_or_else(|| {
                self.trap_error(
                    format!("cannot capture undefined outer binding `{name}`"),
                    Some(span),
                )
            })?;
            out.push((name.clone(), b.value.clone()));
        }
        Ok(out)
    }

    fn build_predicate_lambda(
        &self,
        fields: &BTreeMap<String, Value>,
        clause: &PredicateClause,
    ) -> Result<Rc<crate::model::Computation>, Signal> {
        let captures = self.capture_vars(&clause.free_vars, clause.span)?;
        let param_space = Rc::new(Shape {
            fields: fields.clone(),
            predicate: None,
        });
        Ok(Rc::new(crate::model::Computation::PredicateLambda {
            origin: clause.origin,
            param_space,
            captures,
            expr: Rc::new((*clause.expr).clone()),
        }))
    }

    fn eval_match_selector(
        &mut self,
        subject: &Value,
        selector: &MatchSelector,
        span: Span,
    ) -> Result<bool, Signal> {
        match selector {
            MatchSelector::Value(e) => {
                let target = self.eval_value(e)?;
                Ok(same(subject, &target))
            }
            MatchSelector::Set(s_expr) => {
                let set_val = self.eval_value(s_expr)?;
                sets::require_set(self, &set_val, Some(s_expr.span))?;
                sets::belongs(self, subject, &set_val, Some(span))
            }
        }
    }

    fn eval_binary(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        span: Span,
    ) -> EvalResult {
        // Short-circuit boolean operators first
        if op == BinaryOp::And {
            let lv = self.eval_value(left)?;
            let lb = sets::check_is_bool(self, &lv, Some(left.span))?;
            if !lb {
                return Ok(Completion::Value(Value::Bool(false)));
            }
            let rv = self.eval_value(right)?;
            let rb = sets::check_is_bool(self, &rv, Some(right.span))?;
            return Ok(Completion::Value(Value::Bool(rb)));
        }
        if op == BinaryOp::Or {
            let lv = self.eval_value(left)?;
            let lb = sets::check_is_bool(self, &lv, Some(left.span))?;
            if lb {
                return Ok(Completion::Value(Value::Bool(true)));
            }
            let rv = self.eval_value(right)?;
            let rb = sets::check_is_bool(self, &rv, Some(right.span))?;
            return Ok(Completion::Value(Value::Bool(rb)));
        }

        let lv = self.eval_value(left)?;
        let rv = self.eval_value(right)?;

        match op {
            BinaryOp::Eq => Ok(Completion::Value(Value::Bool(same(&lv, &rv)))),
            BinaryOp::Ne => Ok(Completion::Value(Value::Bool(!same(&lv, &rv)))),
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                let ord = sets::orderable_cmp(self, &lv, &rv, Some(span))?;
                let b = match op {
                    BinaryOp::Lt => ord == std::cmp::Ordering::Less,
                    BinaryOp::Le => ord != std::cmp::Ordering::Greater,
                    BinaryOp::Gt => ord == std::cmp::Ordering::Greater,
                    BinaryOp::Ge => ord != std::cmp::Ordering::Less,
                    _ => unreachable!(),
                };
                Ok(Completion::Value(Value::Bool(b)))
            }
            BinaryOp::In => {
                sets::require_set(self, &rv, Some(right.span))?;
                Ok(Completion::Value(Value::Bool(sets::belongs(
                    self,
                    &lv,
                    &rv,
                    Some(span),
                )?)))
            }
            BinaryOp::SubsetEq => {
                Ok(Completion::Value(Value::Bool(sets::subset(
                    self,
                    &lv,
                    &rv,
                    Some(span),
                )?)))
            }
            BinaryOp::Subset => {
                Ok(Completion::Value(Value::Bool(sets::proper_subset(
                    self,
                    &lv,
                    &rv,
                    Some(span),
                )?)))
            }
            BinaryOp::Union => {
                sets::require_set(self, &lv, Some(left.span))?;
                sets::require_set(self, &rv, Some(right.span))?;
                Ok(Completion::Value(Value::ComposedSet(Rc::new(
                    ComposedSet::Union(lv, rv),
                ))))
            }
            BinaryOp::Diff => {
                sets::require_set(self, &lv, Some(left.span))?;
                sets::require_set(self, &rv, Some(right.span))?;
                let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(rv)));
                Ok(Completion::Value(Value::ComposedSet(Rc::new(
                    ComposedSet::Intersection(lv, comp),
                ))))
            }
            BinaryOp::Intersect => {
                sets::require_set(self, &lv, Some(left.span))?;
                sets::require_set(self, &rv, Some(right.span))?;
                Ok(Completion::Value(Value::ComposedSet(Rc::new(
                    ComposedSet::Intersection(lv, rv),
                ))))
            }
            BinaryOp::RangeHalf | BinaryOp::RangeClosed => {
                if !same_nature(&lv.nature(), &rv.nature()) {
                    return Err(self.trap_error(
                        format!(
                            "range bounds must have the same nature, got {} and {}",
                            lv.nature(),
                            rv.nature()
                        ),
                        Some(span),
                    ));
                }
                if !sets::is_orderable_nature(&lv.nature()) {
                    return Err(self.trap_error(
                        format!(
                            "range bounds nature {} does not implement `_Orderable`",
                            lv.nature()
                        ),
                        Some(span),
                    ));
                }
                let kind = if op == BinaryOp::RangeClosed {
                    RangeKind::Closed
                } else {
                    RangeKind::HalfOpen
                };
                Ok(Completion::Value(Value::RangeSet(Rc::new(RangeSet {
                    lower: lv,
                    upper: rv,
                    kind,
                }))))
            }
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                match (&lv, &rv) {
                    (Value::Int(a), Value::Int(b)) => {
                        let out = match op {
                            BinaryOp::Add => a.add(b),
                            BinaryOp::Sub => a.sub(b),
                            BinaryOp::Mul => a.mul(b),
                            BinaryOp::Div => a.div(b).ok_or_else(|| {
                                self.trap_error("integer division by zero", Some(span))
                            })?,
                            BinaryOp::Mod => a.rem(b).ok_or_else(|| {
                                self.trap_error("integer modulo by zero", Some(span))
                            })?,
                            _ => unreachable!(),
                        };
                        Ok(Completion::Value(Value::Int(out)))
                    }
                    _ => Err(self.trap_error(
                        format!(
                            "arithmetic operator requires `int` operands, got {} and {}",
                            lv.nature(),
                            rv.nature()
                        ),
                        Some(span),
                    )),
                }
            }
            BinaryOp::And | BinaryOp::Or => unreachable!(),
        }
    }
}

/// Dispatches `eval_stmt` preserving `Completion` when `stmt` is an `Expr` statement (for lambda bodies).
impl Evaluator {
    pub fn eval_stmt_as_body(&mut self, stmt: &ast::Stmt) -> EvalResult {
        self.eval_lambda_body_stmt(stmt)
    }

    fn eval_member(&self, obj: &Value, field: &str, span: Span) -> Result<Value, Signal> {
        match obj {
            Value::Record(r) => r.0.get(field).cloned().ok_or_else(|| {
                self.trap_error(format!("record has no field `{field}`"), Some(span))
            }),
            Value::StructValue(sv) => sv.members.get(field).cloned().ok_or_else(|| {
                self.trap_error(
                    format!(
                        "struct-value of {} has no member `{field}`",
                        Nature::Struct(sv.def.clone())
                    ),
                    Some(span),
                )
            }),
            Value::Nature(Nature::Enum(ed)) => {
                if ed.symbols.contains(field) {
                    Ok(Value::EnumValue(Rc::new(EnumValue {
                        def: ed.clone(),
                        symbol: field.to_string(),
                    })))
                } else {
                    Err(self.trap_error(format!("enum has no symbol `{field}`"), Some(span)))
                }
            }
            other => Err(self.trap_error(
                format!(
                    "cannot access member `.{field}` on value of nature {}",
                    other.nature()
                ),
                Some(span),
            )),
        }
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::call::{self, ResolvedCallArgs};
use crate::eval::env::Binding;
use crate::eval::stability::StabilityMode;
use crate::eval::{sets, Completion, EvalResult, Evaluator, Signal};
use crate::model::{
    same, same_nature, ChirpInt, ChirpString, CodePoint, ComposedSet, DependentResult, EnumDef,
    EnumValue, EnumeratedSet, LabelSet, Nature, PredicateSet, RangeKind, RangeSet, Record,
    ResultConstraint, Shape, Signature, StructDef, TupleShape, Value,
};
use crate::syntax::ast::{
    self, BinaryOp, CallArgs, Expr, ExprKind, PredicateClause, Stmt, StmtKind, UnaryOp,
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
                    let is_transient = self.stability.mode() == StabilityMode::TransientPredicate;
                    if !is_transient {
                        self.stability.push(StabilityMode::Strict);
                    }
                    let ok = sets::validate_belonging(self, &val, &c, Some(stmt.span));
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
                self.env.declare(
                    name.clone(),
                    binding,
                    self.modules.is_boot_site(Some(stmt.span)),
                    Some(stmt.span),
                )?;
                Ok(Completion::NoValue)
            }
            StmtKind::LetDestructure {
                modifiers,
                items,
                init,
            } => {
                // 1. Check pairwise distinct local names.
                let mut seen_locals = BTreeSet::new();
                for item in items {
                    if !seen_locals.insert(item.local.clone()) {
                        return Err(self.trap_error(
                            format!("duplicate binding `{}` in destructuring `let`", item.local),
                            Some(item.span),
                        ));
                    }
                }
                // 2. Evaluate each present constraint in source order.
                let mut constraints = Vec::with_capacity(items.len());
                for item in items {
                    let c_opt = match &item.constraint {
                        Some(c_expr) => {
                            let c_val = self.eval_value(c_expr)?;
                            sets::require_set(self, &c_val, Some(c_expr.span))?;
                            Some(c_val)
                        }
                        None => None,
                    };
                    constraints.push(c_opt);
                }
                // 3. Evaluate `init`.
                let val = self.eval_value(init)?;
                // 4. Extract values for every item (verifying all `src` exist before mutating env).
                let mut extracted = Vec::with_capacity(items.len());
                match &val {
                    Value::Record(rec) => {
                        for item in items {
                            let v = rec.0.get(&item.src).ok_or_else(|| {
                                self.trap_error(
                                    format!("record has no field `{}` in destructuring `let`", item.src),
                                    Some(item.span),
                                )
                            })?;
                            extracted.push(v.clone());
                        }
                    }
                    Value::StructValue(sv) => {
                        for item in items {
                            let v = sv.members.get(&item.src).ok_or_else(|| {
                                self.trap_error(
                                    format!("struct has no member `{}` in destructuring `let`", item.src),
                                    Some(item.span),
                                )
                            })?;
                            extracted.push(v.clone());
                        }
                    }
                    Value::Nature(Nature::Enum(edef)) => {
                        for item in items {
                            if !edef.symbols.contains(&item.src) {
                                return Err(self.trap_error(
                                    format!("enum has no symbol `{}` in destructuring `let`", item.src),
                                    Some(item.span),
                                ));
                            }
                            extracted.push(Value::EnumValue(Rc::new(crate::model::EnumValue {
                                def: edef.clone(),
                                symbol: item.src.clone(),
                            })));
                        }
                    }
                    other => {
                        return Err(self.trap_error(
                            format!(
                                "cannot destructure value of nature {} (expected record, struct-value, or enum-definition)",
                                other.nature()
                            ),
                            Some(init.span),
                        ));
                    }
                }
                // 5. Validate every target before introducing any of them.
                let mut bindings = Vec::with_capacity(items.len());
                for ((item, explicit_constraint), item_val) in items
                    .iter()
                    .zip(constraints.into_iter())
                    .zip(extracted.into_iter())
                {
                    let final_constraint = if let Some(c) = explicit_constraint {
                        let is_transient =
                            self.stability.mode() == StabilityMode::TransientPredicate;
                        if !is_transient {
                            self.stability.push(StabilityMode::Strict);
                        }
                        let ok = sets::validate_belonging(self, &item_val, &c, Some(item.span));
                        if !is_transient {
                            let stab = self.stability.finish_strict(Some(item.span));
                            if !ok? {
                                return Err(self.trap_error(
                                    format!(
                                        "value {item_val} does not belong to constraint {c} in `let {}`",
                                        item.local
                                    ),
                                    Some(item.span),
                                ));
                            }
                            stab?;
                        } else if !ok? {
                            return Err(self.trap_error(
                                format!(
                                    "value {item_val} does not belong to constraint {c} in `let {}`",
                                    item.local
                                ),
                                Some(item.span),
                            ));
                        }
                        c
                    } else {
                        Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![item_val.clone()])))
                    };
                    let binding = Binding {
                        value: item_val,
                        constraint: final_constraint,
                        is_mut: item.is_mut,
                        is_final: modifiers.is_final,
                        is_pub: modifiers.is_pub,
                    };
                    self.env.check_declaration(
                        &item.local,
                        self.modules.is_boot_site(Some(item.span)),
                        Some(item.span),
                    )?;
                    bindings.push((item.local.clone(), binding));
                }
                for (name, binding) in bindings {
                    self.env.declare_internal(name, binding);
                }
                Ok(Completion::NoValue)
            }
            StmtKind::Assign {
                target,
                path,
                op,
                value,
            } => {
                let constraint = self.env.find_mut_constraint(target, Some(stmt.span))?;
                let new_root = if path.is_empty() && op.is_none() {
                    self.eval_value(value)?
                } else {
                    let root_val = self.env.get(target).map(|b| b.value.clone()).ok_or_else(|| {
                        self.trap_error(format!("undefined binding `{target}`"), Some(stmt.span))
                    })?;
                    enum ResolvedStep<'a> {
                        Field(Value, &'a str),
                        Index(Value, usize),
                    }
                    let mut intermediates = Vec::with_capacity(path.len());
                    let mut cur = root_val;
                    for seg in path {
                        match seg {
                            ast::PathSegment::Field(field) => {
                                let next = match &cur {
                                    Value::Record(rec) => rec.0.get(field).cloned().ok_or_else(|| {
                                        self.trap_error(
                                            format!(
                                                "record has no field `{field}` in path assignment"
                                            ),
                                            Some(stmt.span),
                                        )
                                    })?,
                                    Value::StructValue(sv) => {
                                        sv.members.get(field).cloned().ok_or_else(|| {
                                            self.trap_error(
                                                format!(
                                                    "struct has no member `{field}` in path assignment"
                                                ),
                                                Some(stmt.span),
                                            )
                                        })?
                                    }
                                    other => {
                                        return Err(self.trap_error(
                                            format!(
                                                "cannot assign member `.{field}` on value of nature {}",
                                                other.nature()
                                            ),
                                            Some(stmt.span),
                                        ));
                                    }
                                };
                                intermediates.push(ResolvedStep::Field(cur, field.as_str()));
                                cur = next;
                            }
                            ast::PathSegment::Index(idx_expr) => {
                                let idx_val = self.eval_value(idx_expr)?;
                                let Value::Seq(items) = &cur else {
                                    return Err(self.trap_error(
                                        format!(
                                            "indexed path assignment requires `_seq`, got {}",
                                            cur.nature()
                                        ),
                                        Some(idx_expr.span),
                                    ));
                                };
                                let Value::Int(idx_int) = &idx_val else {
                                    return Err(self.trap_error(
                                        format!(
                                            "sequence index must be an `int`, got {}",
                                            idx_val.nature()
                                        ),
                                        Some(idx_expr.span),
                                    ));
                                };
                                let Some(idx) = idx_int.to_usize_checked() else {
                                    return Err(self.trap_error(
                                        format!("index {idx_int} out of bounds"),
                                        Some(idx_expr.span),
                                    ));
                                };
                                let Some(next) = items.get(idx).cloned() else {
                                    return Err(self.trap_error(
                                        format!(
                                            "index {idx} out of bounds for sequence of length {}",
                                            items.len()
                                        ),
                                        Some(idx_expr.span),
                                    ));
                                };
                                intermediates.push(ResolvedStep::Index(cur, idx));
                                cur = next;
                            }
                        }
                    }
                    let rhs_val = self.eval_value(value)?;
                    let mut rebuilt = if let Some(bin_op) = op {
                        match self.eval_compound_op(*bin_op, cur, rhs_val, stmt.span)? {
                            Completion::Value(v) => v,
                            Completion::NoValue => {
                                return Err(self.trap_error(
                                    "compound assignment operator completed without a value",
                                    Some(stmt.span),
                                ));
                            }
                        }
                    } else {
                        rhs_val
                    };
                    for step in intermediates.into_iter().rev() {
                        rebuilt = match step {
                            ResolvedStep::Field(Value::Record(rec), field) => {
                                let mut map = rec.0.clone();
                                map.insert(field.to_string(), rebuilt);
                                Value::Record(Rc::new(Record(map)))
                            }
                            ResolvedStep::Field(Value::StructValue(sv), field) => {
                                let mut members = sv.members.clone();
                                members.insert(field.to_string(), rebuilt);
                                let new_sv = call::construct_struct_from_fields(
                                    self,
                                    &sv.def,
                                    &members,
                                    Some(stmt.span),
                                )?;
                                Value::StructValue(new_sv)
                            }
                            ResolvedStep::Index(Value::Seq(items), idx) => {
                                let mut vec = items.to_vec();
                                vec[idx] = rebuilt;
                                Value::Seq(Rc::from(vec))
                            }
                            _ => unreachable!(),
                        };
                    }
                    rebuilt
                };
                let is_transient = self.stability.mode() == StabilityMode::TransientPredicate;
                if !is_transient {
                    self.stability.push(StabilityMode::Strict);
                }
                let ok = sets::validate_belonging(self, &new_root, &constraint, Some(stmt.span));
                if !is_transient {
                    let stab = self.stability.finish_strict(Some(stmt.span));
                    if !ok? {
                        return Err(self.trap_error(
                            format!(
                                "reassigned value {new_root} does not belong to constraint {constraint} of `{target}`"
                            ),
                            Some(value.span),
                        ));
                    }
                    stab?;
                } else if !ok? {
                    return Err(self.trap_error(
                        format!(
                            "reassigned value {new_root} does not belong to constraint {constraint} of `{target}`"
                        ),
                        Some(value.span),
                    ));
                }
                self.env
                    .update_mut_value(target, new_root, Some(stmt.span))?;
                Ok(Completion::NoValue)
            }
            StmtKind::Expr(expr) => {
                // Statement context: evaluate and discard any yielded value.
                let _ = self.eval_expr(expr)?;
                Ok(Completion::NoValue)
            }
            StmtKind::Block { label, entries } => {
                if let Some(lbl) = label {
                    if lbl.starts_with('_') && !self.modules.is_boot_site(Some(stmt.span)) {
                        return Err(self.trap_error(
                            format!("cannot define reserved label `#{lbl}` outside bootstrap"),
                            Some(stmt.span),
                        ));
                    }
                }
                self.env.push_block();
                let res = (|| -> EvalResult {
                    for s in entries {
                        let _ = self.eval_stmt(s)?;
                    }
                    Ok(Completion::NoValue)
                })();
                self.env.pop_block();
                match res {
                    Err(Signal::Break(b))
                        if b.label.as_deref() == label.as_deref() && label.is_some() =>
                    {
                        Ok(Completion::NoValue)
                    }
                    other => other,
                }
            }
            StmtKind::While { label, cond, body } => {
                if let Some(lbl) = label {
                    if lbl.starts_with('_') && !self.modules.is_boot_site(Some(stmt.span)) {
                        return Err(self.trap_error(
                            format!("cannot define reserved label `#{lbl}` outside bootstrap"),
                            Some(stmt.span),
                        ));
                    }
                }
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
                        Err(Signal::Continue(c))
                            if c.label.is_none()
                                || (label.is_some() && c.label.as_deref() == label.as_deref()) =>
                        {
                            continue
                        }
                        Err(Signal::Break(b))
                            if (b.label.is_none()
                                || (label.is_some() && b.label.as_deref() == label.as_deref()))
                                && b.value.is_none() =>
                        {
                            break
                        }
                        Err(Signal::Break(b))
                            if label.is_some()
                                && b.label.as_deref() == label.as_deref()
                                && b.value.is_some() =>
                        {
                            let l = b.label.as_deref().unwrap();
                            return Err(self.trap_error(
                                format!("cannot `break #{l}` with a value from a `while` loop"),
                                Some(b.span),
                            ));
                        }
                        Err(other) => return Err(other),
                    }
                }
                Ok(Completion::NoValue)
            }
            StmtKind::For {
                label,
                var,
                source,
                body,
            } => {
                if let Some(lbl) = label {
                    if lbl.starts_with('_') && !self.modules.is_boot_site(Some(stmt.span)) {
                        return Err(self.trap_error(
                            format!("cannot define reserved label `#{lbl}` outside bootstrap"),
                            Some(stmt.span),
                        ));
                    }
                }
                if var.starts_with('_') && !self.modules.is_boot_site(Some(stmt.span)) {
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
                        Err(Signal::Continue(c))
                            if c.label.is_none()
                                || (label.is_some() && c.label.as_deref() == label.as_deref()) =>
                        {
                            continue
                        }
                        Err(Signal::Break(b))
                            if (b.label.is_none()
                                || (label.is_some() && b.label.as_deref() == label.as_deref()))
                                && b.value.is_none() =>
                        {
                            break
                        }
                        Err(Signal::Break(b))
                            if label.is_some()
                                && b.label.as_deref() == label.as_deref()
                                && b.value.is_some() =>
                        {
                            let l = b.label.as_deref().unwrap();
                            return Err(self.trap_error(
                                format!("cannot `break #{l}` with a value from a `for` loop"),
                                Some(b.span),
                            ));
                        }
                        Err(other) => return Err(other),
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
            StmtKind::Impl(imp) => self.eval_impl_stmt(imp, stmt.span),
        }
    }

    fn eval_impl_stmt(&mut self, imp: &ast::ImplStmt, span: Span) -> EvalResult {
        let tr_val = self.eval_value(&imp.trait_expr)?;
        let Value::Trait(tr) = tr_val else {
            return Err(self.trap_error(
                format!("`impl` trait must be a trait, got {}", tr_val.nature()),
                Some(imp.trait_expr.span),
            ));
        };
        let nat_val = self.eval_value(&imp.target_expr)?;
        let Value::Nature(nat) = nat_val else {
            return Err(self.trap_error(
                format!("`impl` target must be a nature, got {}", nat_val.nature()),
                Some(imp.target_expr.span),
            ));
        };
        self.check_registry_authority(&tr, &nat, Some(span))?;
        let iface = self.resolve_interface(&tr, &nat, Some(span))?;
        let mut fields = BTreeMap::new();
        for entry in &imp.entries {
            let val = self.eval_value(&entry.value)?;
            if fields.insert(entry.name.clone(), val).is_some() {
                return Err(self.trap_error(
                    format!("duplicate field `{}` in `impl` block", entry.name),
                    Some(entry.span),
                ));
            }
        }
        let sv = call::construct_struct_from_fields(self, &iface, &fields, Some(span))?;
        self.implement_trait(&tr, &nat, Value::StructValue(sv), Some(span))?;
        Ok(Completion::NoValue)
    }

    fn eval_trait_def_expr(&mut self, td: &ast::TraitDef, span: Span) -> EvalResult {
        self.env.check_declaration(
            &td.self_param,
            self.modules.is_boot_site(Some(span)),
            Some(span),
        )?;
        let captures = self.capture_vars(&td.free_vars, span)?;
        let mut field_map = BTreeMap::new();
        field_map.insert(td.self_param.clone(), Value::Nature(Nature::Nature));
        let param_space = Rc::new(Shape {
            fields: field_map,
            predicate: None,
        });
        let body = Rc::new(Stmt {
            span,
            kind: StmtKind::Expr(Expr {
                span,
                kind: ExprKind::StructDef {
                    origin: td.struct_origin,
                    slots: td.slots.clone(),
                    predicate: td.predicate.clone(),
                },
            }),
        });
        let comp = Rc::new(crate::model::Computation::UserLambda {
            origin: td.factory_origin,
            param_space,
            param_defaults: Rc::new(Record(BTreeMap::new())),
            param_order: vec![td.self_param.clone()],
            param_names: vec![td.self_param.clone()],
            captures,
            lexical_finals: self.env.lexical_finals(),
            result_constraint: None,
            body,
        });
        let tr = self.make_trait(Value::Computation(comp), Some(td.trait_origin), Some(span))?;
        Ok(Completion::Value(Value::Trait(tr)))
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
            ExprKind::LabelSet(name) => Ok(Completion::Value(Value::LabelSet(Rc::new(LabelSet(
                name.clone(),
            ))))),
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
                    UnaryOp::Neg => self.eval_unary_neg(val, expr.span),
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
                    UnaryOp::DerefSet => {
                        sets::require_set(self, &val, Some(inner.span))?;
                        Ok(Completion::Value(Value::DerefSet(Rc::new(
                            crate::model::set::DerefSet(val),
                        ))))
                    }
                    UnaryOp::Deref => self.eval_deref(val, expr.span),
                    UnaryOp::CmpEq => Ok(Completion::Value(Value::EnumeratedSet(Rc::new(
                        EnumeratedSet(vec![val]),
                    )))),
                    UnaryOp::CmpNe => {
                        let single = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![val])));
                        Ok(Completion::Value(Value::ComposedSet(Rc::new(
                            ComposedSet::Complement(single),
                        ))))
                    }
                    UnaryOp::CmpLt | UnaryOp::CmpLe | UnaryOp::CmpGt | UnaryOp::CmpGe => {
                        if !sets::is_orderable_nature(self, &val.nature()) {
                            return Err(self.trap_error(
                                format!(
                                    "range bound nature {} does not implement `_Orderable`",
                                    val.nature()
                                ),
                                Some(expr.span),
                            ));
                        }
                        let rs = match op {
                            UnaryOp::CmpLt => RangeSet::below(val, false),
                            UnaryOp::CmpLe => RangeSet::below(val, true),
                            UnaryOp::CmpGt => RangeSet::above(val, false),
                            UnaryOp::CmpGe => RangeSet::above(val, true),
                            _ => unreachable!(),
                        };
                        Ok(Completion::Value(Value::RangeSet(Rc::new(rs))))
                    }
                }
            }
            ExprKind::Binary { op, left, right } => self.eval_binary(*op, left, right, expr.span),
            ExprKind::Member { object, field } => {
                let obj = self.eval_value(object)?;
                self.eval_member(&obj, field, expr.span)
                    .map(Completion::Value)
            }
            ExprKind::Index { object, index } => {
                let obj = self.eval_value(object)?;
                let idx_val = self.eval_value(index)?;
                if let Some(index_trait) = self.registry.indexable_trait.clone() {
                    let nat = obj.nature();
                    let Some(impl_sv) =
                        self.get_trait_implementation(&index_trait, &nat, Some(expr.span))?
                    else {
                        return Err(self.trap_error(
                            format!("nature {nat} does not implement `_Indexable`"),
                            Some(expr.span),
                        ));
                    };
                    let can_fn = impl_sv
                        .members
                        .get("can_index")
                        .ok_or_else(|| {
                            self.trap_error(
                                "`_Indexable` implementation missing `can_index`",
                                Some(expr.span),
                            )
                        })?
                        .clone();
                    let index_fn = impl_sv
                        .members
                        .get("index")
                        .ok_or_else(|| {
                            self.trap_error(
                                "`_Indexable` implementation missing `index`",
                                Some(expr.span),
                            )
                        })?
                        .clone();
                    let mut args = BTreeMap::new();
                    args.insert("self".to_string(), obj);
                    args.insert("index".to_string(), idx_val.clone());
                    let arg_rec = Value::Record(Rc::new(Record(args)));
                    let can_ok = match call::invoke_value_direct(
                        self,
                        &can_fn,
                        arg_rec.clone(),
                        Some(expr.span),
                    )? {
                        Completion::Value(Value::Bool(b)) => b,
                        Completion::Value(other) => {
                            return Err(self.trap_error(
                                format!(
                                    "`_Indexable.can_index` must return a bool, got {}",
                                    other.nature()
                                ),
                                Some(expr.span),
                            ));
                        }
                        Completion::NoValue => {
                            return Err(self.trap_error(
                                "`_Indexable.can_index` completed without returning a bool",
                                Some(expr.span),
                            ));
                        }
                    };
                    if !can_ok {
                        return Err(self.trap_error(
                            format!("cannot index value of nature {nat} at {idx_val}"),
                            Some(expr.span),
                        ));
                    }
                    return match call::invoke_value_direct(
                        self,
                        &index_fn,
                        arg_rec,
                        Some(expr.span),
                    )? {
                        Completion::Value(v) => Ok(Completion::Value(v)),
                        Completion::NoValue => Err(self.trap_error(
                            "`_Indexable.index` completed without yielding a value",
                            Some(expr.span),
                        )),
                    };
                }

                let Value::Int(idx_int) = idx_val else {
                    return Err(self.trap_error(
                        format!("index must be an `int`, got {}", idx_val.nature()),
                        Some(index.span),
                    ));
                };
                let Some(idx) = idx_int.to_usize_checked() else {
                    return Err(
                        self.trap_error(format!("index {idx_int} out of bounds"), Some(index.span))
                    );
                };
                match &obj {
                    Value::Seq(items) => items
                        .get(idx)
                        .cloned()
                        .map(Completion::Value)
                        .ok_or_else(|| {
                            self.trap_error(
                                format!(
                                    "index {idx} out of bounds for sequence of length {}",
                                    items.len()
                                ),
                                Some(expr.span),
                            )
                        }),
                    Value::String(s) => s
                        .get(idx)
                        .map(|cp| Completion::Value(Value::Char(cp)))
                        .ok_or_else(|| {
                            self.trap_error(
                                format!(
                                    "index {idx} out of bounds for string of length {}",
                                    s.len()
                                ),
                                Some(expr.span),
                            )
                        }),
                    other => Err(self.trap_error(
                        format!("cannot index value of nature {}", other.nature()),
                        Some(expr.span),
                    )),
                }
            }
            ExprKind::Call { callee, args } => self.eval_call_expr(callee, args, expr.span),
            ExprKind::Pipe {
                lhs,
                callee,
                unnamed,
                named,
                ..
            } => self.eval_pipe_expr(lhs, callee, unnamed, named, expr.span),
            ExprKind::EnumeratedSet(items) => self.eval_enumerated_set_expr(items),
            ExprKind::RecordLit(fields) => self.eval_record_lit_expr(fields),
            ExprKind::RecordUpdate { base, overrides } => {
                let base_val = self.eval_value(base)?;
                let mut map = match &base_val {
                    Value::Record(r) => r.0.clone(),
                    Value::StructValue(sv) => sv.members.clone(),
                    other => {
                        return Err(self.trap_error(
                            format!(
                                "record update base must be a record or struct-value (belonging to `has {{}}`), got {}",
                                other.nature()
                            ),
                            Some(base.span),
                        ));
                    }
                };
                let mut seen = BTreeSet::new();
                for f in overrides {
                    if !seen.insert(f.name.clone()) {
                        return Err(self.trap_error(
                            format!("duplicate field `{}` in record update", f.name),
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
            } => self.eval_predicate_set_expr(var, domain.as_deref(), predicate),
            ExprKind::ShapeExpr { fields, predicate } => {
                self.eval_shape_expr(fields, predicate.as_ref())
            }
            ExprKind::TupleLit(items) => self.eval_tuple_lit(items),
            ExprKind::TupleShapeExpr(items) => self.eval_tuple_shape_expr(items),
            ExprKind::StructDef {
                origin,
                slots,
                predicate,
            } => self.eval_struct_def_expr(*origin, slots, predicate.as_ref()),
            ExprKind::TraitDef(td) => self.eval_trait_def_expr(td, expr.span),
            ExprKind::Mutual(m) => {
                self.eval_mutual_expr(m.origin, &m.entries, &m.free_vars, expr.span)
            }
            ExprKind::EnumDef { origin, symbols } => {
                self.eval_enum_def_expr(*origin, symbols, expr.span)
            }
            ExprKind::Lambda {
                origin,
                params,
                param_predicate,
                result_constraint,
                body,
                free_vars,
            } => self.eval_lambda_expr(
                *origin,
                params,
                param_predicate.as_ref(),
                result_constraint.as_deref(),
                body,
                free_vars,
                expr.span,
            ),
            ExprKind::Signature {
                params,
                param_predicate,
                result,
            } => self.eval_signature_expr(params, param_predicate.as_ref(), result.as_deref()),
            ExprKind::DoBlock {
                label,
                constraint,
                entries,
                tail,
            } => self.eval_do_block_expr(
                label.as_deref(),
                constraint.as_deref(),
                entries,
                tail.as_deref(),
                expr.span,
            ),
            ExprKind::Return { value } => {
                let val = match value {
                    Some(v_expr) => Some(self.eval_value(v_expr)?),
                    None => None,
                };
                Err(Signal::Return(Box::new(crate::eval::ReturnSignal {
                    span: expr.span,
                    value: val,
                })))
            }
            ExprKind::Break { label, value } => {
                let val = match value {
                    Some(v_expr) => Some(self.eval_value(v_expr)?),
                    None => None,
                };
                Err(Signal::Break(Box::new(crate::eval::BreakSignal {
                    span: expr.span,
                    label: label.clone(),
                    value: val,
                })))
            }
            ExprKind::Continue { label } => {
                Err(Signal::Continue(Box::new(crate::eval::ContinueSignal {
                    span: expr.span,
                    label: label.clone(),
                })))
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
            lexical_finals: self.env.lexical_finals(),
            expr: Rc::new((*clause.expr).clone()),
        }))
    }

    fn eval_match_selector(
        &mut self,
        subject: &Value,
        selector: &Expr,
        span: Span,
    ) -> Result<bool, Signal> {
        let set_val = self.eval_value(selector)?;
        sets::require_set(self, &set_val, Some(selector.span))?;
        sets::belongs(self, subject, &set_val, Some(span))
    }

    fn eval_binary(&mut self, op: BinaryOp, left: &Expr, right: &Expr, span: Span) -> EvalResult {
        // Short-circuit boolean operators first (with registry-stability absence isolation).
        if op == BinaryOp::And {
            let cur_mode = self.stability.mode();
            self.stability.push(cur_mode);
            let lv_res = self.eval_value(left);
            let frame_l = self.stability.pop();
            let lv = lv_res?;
            let lb = sets::check_is_bool(self, &lv, Some(left.span))?;
            if !lb {
                self.stability.merge_absences(frame_l.open_absences);
                return Ok(Completion::Value(Value::Bool(false)));
            }
            self.stability.push(cur_mode);
            let rv_res = self.eval_value(right);
            let frame_r = self.stability.pop();
            let rv = rv_res?;
            let rb = sets::check_is_bool(self, &rv, Some(right.span))?;
            if rb {
                self.stability.merge_absences(frame_l.open_absences);
            }
            self.stability.merge_absences(frame_r.open_absences);
            return Ok(Completion::Value(Value::Bool(rb)));
        }
        if op == BinaryOp::Or {
            let cur_mode = self.stability.mode();
            self.stability.push(cur_mode);
            let lv_res = self.eval_value(left);
            let frame_l = self.stability.pop();
            let lv = lv_res?;
            let lb = sets::check_is_bool(self, &lv, Some(left.span))?;
            if lb {
                self.stability.merge_absences(frame_l.open_absences);
                return Ok(Completion::Value(Value::Bool(true)));
            }
            self.stability.push(cur_mode);
            let rv_res = self.eval_value(right);
            let frame_r = self.stability.pop();
            let rv = rv_res?;
            let rb = sets::check_is_bool(self, &rv, Some(right.span))?;
            if !rb {
                self.stability.merge_absences(frame_l.open_absences);
            }
            self.stability.merge_absences(frame_r.open_absences);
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
            BinaryOp::NotIn => {
                sets::require_set(self, &rv, Some(right.span))?;
                Ok(Completion::Value(Value::Bool(!sets::belongs(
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
                if !sets::is_orderable_nature(self, &lv.nature()) {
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
                Ok(Completion::Value(Value::RangeSet(Rc::new(
                    RangeSet::two_bounded(lv, rv, kind),
                ))))
            }
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod => self.eval_binary_arith(op, lv, rv, span),
            BinaryOp::And | BinaryOp::Or => unreachable!(),
        }
    }

    fn eval_compound_op(
        &mut self,
        op: BinaryOp,
        lv: Value,
        rv: Value,
        span: Span,
    ) -> EvalResult {
        match op {
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod => self.eval_binary_arith(op, lv, rv, span),
            _ => unreachable!("invalid compound assignment operator"),
        }
    }

    fn eval_binary_arith(
        &mut self,
        op: BinaryOp,
        lv: Value,
        rv: Value,
        span: Span,
    ) -> EvalResult {
        let (trait_opt, trait_name, method_name) = match op {
            BinaryOp::Add => (self.registry.add_trait.clone(), "_Add", "add"),
            BinaryOp::Sub => (self.registry.sub_trait.clone(), "_Sub", "sub"),
            BinaryOp::Mul => (self.registry.mul_trait.clone(), "_Mul", "mul"),
            BinaryOp::Div => (self.registry.div_trait.clone(), "_Div", "div"),
            BinaryOp::Mod => (self.registry.rem_trait.clone(), "_Rem", "rem"),
            _ => unreachable!("non-arithmetic binary operator"),
        };

        // Pre-bootstrap or built-in `int` fast path when `int` implements the registered trait.
        if let Value::Int(a) = &lv {
            let int_enabled = match &trait_opt {
                Some(tr) => self.registry.implements(tr, &Nature::Int),
                None => true,
            };
            if int_enabled {
                if let Value::Int(b) = &rv {
                    let out = match op {
                        BinaryOp::Add => a.add(b),
                        BinaryOp::Sub => a.sub(b),
                        BinaryOp::Mul => a.mul(b),
                        BinaryOp::Div => a.div(b).ok_or_else(|| {
                            self.trap_error("integer division by zero", Some(span))
                        })?,
                        BinaryOp::Mod => a.rem(b).ok_or_else(|| {
                            self.trap_error("integer remainder by zero", Some(span))
                        })?,
                        _ => unreachable!(),
                    };
                    return Ok(Completion::Value(Value::Int(out)));
                }
                let expected = match op {
                    BinaryOp::Div | BinaryOp::Mod => "`int \\ {0}`",
                    _ => "`int`",
                };
                return Err(self.trap_error(
                    format!(
                        "`int` {trait_name} right-hand operand must belong to {expected}, got {}",
                        rv.nature()
                    ),
                    Some(span),
                ));
            }
        }

        let Some(tr) = trait_opt else {
            return Err(self.trap_error(
                format!(
                    "arithmetic operator requires `int` operands, got {} and {}",
                    lv.nature(),
                    rv.nature()
                ),
                Some(span),
            ));
        };

        let nat = lv.nature();
        let Some(impl_sv) = self.registry.get_implementation(&tr, &nat) else {
            return Err(self.trap_error(
                format!("nature {nat} does not implement `{trait_name}`"),
                Some(span),
            ));
        };
        let op_fn = impl_sv
            .members
            .get(method_name)
            .ok_or_else(|| {
                self.trap_error(
                    format!("`{trait_name}` implementation missing `{method_name}`"),
                    Some(span),
                )
            })?
            .clone();

        let mut args = BTreeMap::new();
        args.insert("self".to_string(), lv);
        args.insert("rhs".to_string(), rv);
        let arg_rec = Value::Record(Rc::new(Record(args)));

        match call::invoke_value_direct(self, &op_fn, arg_rec, Some(span))? {
            Completion::Value(v) => Ok(Completion::Value(v)),
            Completion::NoValue => Err(self.trap_error(
                format!("`{trait_name}.{method_name}` completed without yielding a value"),
                Some(span),
            )),
        }
    }

    fn eval_unary_neg(&mut self, val: Value, span: Span) -> EvalResult {
        let trait_opt = self.registry.neg_trait.clone();

        // Pre-bootstrap or built-in `int` fast path when `int` implements `_Neg`.
        if let Value::Int(a) = &val {
            let int_enabled = match &trait_opt {
                Some(tr) => self.registry.implements(tr, &Nature::Int),
                None => true,
            };
            if int_enabled {
                return Ok(Completion::Value(Value::Int(a.neg())));
            }
        }

        let Some(tr) = trait_opt else {
            return Err(self.trap_error(
                format!("unary `-` requires an `int`, got {}", val.nature()),
                Some(span),
            ));
        };

        let nat = val.nature();
        let Some(impl_sv) = self.registry.get_implementation(&tr, &nat) else {
            return Err(self.trap_error(
                format!("nature {nat} does not implement `_Neg`"),
                Some(span),
            ));
        };
        let op_fn = impl_sv
            .members
            .get("neg")
            .ok_or_else(|| {
                self.trap_error("`_Neg` implementation missing `neg`", Some(span))
            })?
            .clone();

        let mut args = BTreeMap::new();
        args.insert("self".to_string(), val);
        let arg_rec = Value::Record(Rc::new(Record(args)));

        match call::invoke_value_direct(self, &op_fn, arg_rec, Some(span))? {
            Completion::Value(v) => Ok(Completion::Value(v)),
            Completion::NoValue => Err(self.trap_error(
                "`_Neg.neg` completed without yielding a value",
                Some(span),
            )),
        }
    }

    fn eval_deref(&mut self, val: Value, span: Span) -> EvalResult {
        let Some(deref_trait) = self.registry.dereferenceable_trait.clone() else {
            return Err(self.trap_error("`_Dereferenceable` trait is not registered", Some(span)));
        };
        let nat = val.nature();
        let Some(impl_sv) = self.registry.get_implementation(&deref_trait, &nat) else {
            return Err(self.trap_error(
                format!("value of nature {nat} does not implement `_Dereferenceable`"),
                Some(span),
            ));
        };
        let can_fn = impl_sv
            .members
            .get("can_deref")
            .ok_or_else(|| {
                self.trap_error(
                    "`_Dereferenceable` implementation missing `can_deref`",
                    Some(span),
                )
            })?
            .clone();
        let deref_fn = impl_sv
            .members
            .get("deref")
            .ok_or_else(|| {
                self.trap_error(
                    "`_Dereferenceable` implementation missing `deref`",
                    Some(span),
                )
            })?
            .clone();
        let mut args = BTreeMap::new();
        args.insert("self".to_string(), val.clone());
        let arg_rec = Value::Record(Rc::new(Record(args)));
        let can_ok = match call::invoke_value_direct(self, &can_fn, arg_rec.clone(), Some(span))? {
            Completion::Value(Value::Bool(b)) => b,
            Completion::Value(other) => {
                return Err(self.trap_error(
                    format!(
                        "`_Dereferenceable.can_deref` must return a bool, got {}",
                        other.nature()
                    ),
                    Some(span),
                ));
            }
            Completion::NoValue => {
                return Err(self.trap_error(
                    "`_Dereferenceable.can_deref` completed without returning a bool",
                    Some(span),
                ));
            }
        };
        if !can_ok {
            return Err(self.trap_error(
                format!("cannot dereference value {val} (can_deref returned false)"),
                Some(span),
            ));
        }
        match call::invoke_value_direct(self, &deref_fn, arg_rec, Some(span))? {
            Completion::Value(v) => Ok(Completion::Value(v)),
            Completion::NoValue => Err(self.trap_error(
                "`_Dereferenceable.deref` completed without yielding a value",
                Some(span),
            )),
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
            Value::Trait(tr) => Ok(Value::TraitDispatcher(tr.clone(), Rc::from(field))),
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

    #[inline(never)]
    fn eval_do_block_expr(
        &mut self,
        label: Option<&str>,
        constraint: Option<&Expr>,
        entries: &[Stmt],
        tail: Option<&Expr>,
        span: Span,
    ) -> EvalResult {
        if let Some(lbl) = label {
            if lbl.starts_with('_') && !self.modules.is_boot_site(Some(span)) {
                return Err(self.trap_error(
                    format!("cannot define reserved label `#{lbl}` outside bootstrap"),
                    Some(span),
                ));
            }
        }
        let explicit_constraint = match constraint {
            Some(c_expr) => {
                let c_val = self.eval_value(c_expr)?;
                sets::require_set(self, &c_val, Some(c_expr.span))?;
                Some(c_val)
            }
            None => None,
        };
        self.env.push_block();
        let res = (|| -> EvalResult {
            for s in entries {
                let _ = self.eval_stmt(s)?;
            }
            match tail {
                Some(t) => self.eval_expr(t),
                None => Ok(Completion::NoValue),
            }
        })();
        self.env.pop_block();
        let completion = match res {
            Ok(c) => c,
            Err(Signal::Break(b)) if label.is_some() && b.label.as_deref() == label => {
                match b.value {
                    Some(v) => Completion::Value(v),
                    None => Completion::NoValue,
                }
            }
            Err(other) => return Err(other),
        };
        if let Some(rc) = explicit_constraint {
            match completion {
                Completion::NoValue => {
                    return Err(self.trap_error(
                        format!(
                            "constrained `do` block completed normally without yielding a value (expected value in {rc})"
                        ),
                        Some(span),
                    ));
                }
                Completion::Value(v) => {
                    let is_transient = self.stability.mode() == StabilityMode::TransientPredicate;
                    if !is_transient {
                        self.stability.push(StabilityMode::Strict);
                    }
                    let ok = sets::belongs(self, &v, &rc, Some(span));
                    if !is_transient {
                        let stab = self.stability.finish_strict(Some(span));
                        if !ok? {
                            return Err(self.trap_error(
                                format!(
                                    "value {v} yielded by `do` block does not belong to constraint {rc}"
                                ),
                                Some(span),
                            ));
                        }
                        stab?;
                    } else if !ok? {
                        return Err(self.trap_error(
                            format!(
                                "value {v} yielded by `do` block does not belong to constraint {rc}"
                            ),
                            Some(span),
                        ));
                    }
                    return Ok(Completion::Value(v));
                }
            }
        }
        Ok(completion)
    }

    #[inline(never)]
    fn eval_call_expr(&mut self, callee: &Expr, args: &CallArgs, span: Span) -> EvalResult {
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
        if matches!(&callee.kind, ExprKind::Ident(name) if name == "_promise")
            && matches!(&callee_val, Value::Computation(c) if matches!(c.as_ref(), crate::model::Computation::Native {id: crate::model::NativeId::ComputePromise, ..}))
        {
            let condition = match args {
                CallArgs::Positional { unnamed, named }
                    if unnamed.len() == 1 && named.is_empty() =>
                {
                    unnamed.first()
                }
                CallArgs::Named(fields) if fields.len() == 1 && fields[0].name == "cond" => {
                    Some(&fields[0].value)
                }
                _ => None,
            };
            if let Some(Expr {
                kind:
                    ExprKind::Binary {
                        op: BinaryOp::In,
                        left,
                        right,
                    },
                span: test_span,
            }) = condition
            {
                let candidate = self.eval_value(left)?;
                let set = self.eval_value(right)?;
                let revision = self.registry.revision();
                let observations = self.stability.absence_observations;
                let passed = sets::belongs(self, &candidate, &set, Some(*test_span))?;
                let stable = self.stability.absence_observations == observations;
                let args = match args {
                    CallArgs::Positional { .. } => ResolvedCallArgs::Positional {
                        unnamed: vec![Value::Bool(passed)],
                        named: BTreeMap::new(),
                    },
                    _ => ResolvedCallArgs::Named(BTreeMap::from([(
                        "cond".into(),
                        Value::Bool(passed),
                    )])),
                };
                let result = call::call_callable(self, &callee_val, args, Some(span))?;
                self.env.remember(crate::eval::env::BelongingFact {
                    candidate,
                    set,
                    revision,
                    stable,
                });
                return Ok(result);
            }
        }
        let resolved = match args {
            CallArgs::Empty => ResolvedCallArgs::Empty,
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
            CallArgs::Positional { unnamed, named } => {
                let mut unnamed_vals = Vec::with_capacity(unnamed.len());
                for arg in unnamed {
                    unnamed_vals.push(self.eval_value(arg)?);
                }
                let mut map = BTreeMap::new();
                for f in named {
                    if map.contains_key(&f.name) {
                        return Err(self.trap_error(
                            format!("duplicate named argument `{}`", f.name),
                            Some(f.span),
                        ));
                    }
                    let v = self.eval_value(&f.value)?;
                    map.insert(f.name.clone(), v);
                }
                ResolvedCallArgs::Positional {
                    unnamed: unnamed_vals,
                    named: map,
                }
            }
            CallArgs::Spread { base, overrides } => {
                let base_val = self.eval_value(base)?;
                let mut map = match &base_val {
                    Value::Record(r) => r.0.clone(),
                    Value::StructValue(sv) => sv.members.clone(),
                    other => {
                        return Err(self.trap_error(
                            format!(
                                "spread operand must be a record or struct-value (belonging to `has {{}}`), got {}",
                                other.nature()
                            ),
                            Some(base.span),
                        ));
                    }
                };
                let mut seen_overrides = std::collections::BTreeSet::new();
                for f in overrides {
                    if !seen_overrides.insert(f.name.clone()) {
                        return Err(self.trap_error(
                            format!("duplicate named override `{}` in spread call", f.name),
                            Some(f.span),
                        ));
                    }
                    let v = self.eval_value(&f.value)?;
                    map.insert(f.name.clone(), v);
                }
                ResolvedCallArgs::Named(map)
            }
        };
        let res = call::call_from_syntax(self, &callee_val, resolved.clone(), Some(span))?;
        if let (Some(sv), Completion::Value(br_val), ResolvedCallArgs::Named(arg_map)) =
            (set_impl_for_br, &res, &resolved)
        {
            if let (Some(self_arg), Some(cands_arg), Some(b_fn)) = (
                arg_map.get("self"),
                arg_map.get("candidates"),
                sv.members.get("belongs"),
            ) {
                if sets::is_set(self, self_arg) {
                    let br = sets::BelongsRange::from_value(self, br_val, Some(span))?;
                    sets::verify_belongs_range_obligation(
                        self,
                        self_arg,
                        cands_arg,
                        br,
                        b_fn,
                        Some(span),
                    )?;
                }
            }
        }
        Ok(res)
    }

    #[inline(never)]
    fn eval_pipe_expr(
        &mut self,
        lhs: &Expr,
        callee: &Expr,
        unnamed: &[Expr],
        named: &[ast::FieldAssign],
        span: Span,
    ) -> EvalResult {
        let first_val = self.eval_value(lhs)?;
        let callee_val = self.eval_value(callee)?;
        let mut unnamed_vals = Vec::with_capacity(1 + unnamed.len());
        unnamed_vals.push(first_val);
        for arg in unnamed {
            unnamed_vals.push(self.eval_value(arg)?);
        }
        let mut map = BTreeMap::new();
        for f in named {
            if map.contains_key(&f.name) {
                return Err(self.trap_error(
                    format!("duplicate named argument `{}`", f.name),
                    Some(f.span),
                ));
            }
            let v = self.eval_value(&f.value)?;
            map.insert(f.name.clone(), v);
        }
        let resolved = ResolvedCallArgs::Positional {
            unnamed: unnamed_vals,
            named: map,
        };
        call::call_from_syntax(self, &callee_val, resolved, Some(span))
    }

    #[inline(never)]
    fn eval_tuple_lit(&mut self, items: &[Expr]) -> Result<Completion, Signal> {
        let mut vals = Vec::with_capacity(items.len());
        for item in items {
            vals.push(self.eval_value(item)?);
        }
        Ok(Completion::Value(Value::Seq(vals.into())))
    }

    #[inline(never)]
    fn eval_tuple_shape_expr(&mut self, items: &[Expr]) -> Result<Completion, Signal> {
        let mut constraints = Vec::with_capacity(items.len());
        for item in items {
            let c = self.eval_value(item)?;
            sets::require_set(self, &c, Some(item.span))?;
            constraints.push(c);
        }
        Ok(Completion::Value(Value::TupleShape(Rc::new(TupleShape(
            constraints,
        )))))
    }

    fn eval_shape_expr(
        &mut self,
        fields: &[ast::ShapeField],
        predicate: Option<&PredicateClause>,
    ) -> EvalResult {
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

    #[inline(never)]
    fn eval_enumerated_set_expr(&mut self, items: &[Expr]) -> EvalResult {
        let mut vals = Vec::with_capacity(items.len());
        for item in items {
            vals.push(self.eval_value(item)?);
        }
        Ok(Completion::Value(Value::EnumeratedSet(Rc::new(
            EnumeratedSet::from_values(vals),
        ))))
    }

    #[inline(never)]
    fn eval_record_lit_expr(&mut self, fields: &[ast::FieldAssign]) -> EvalResult {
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

    #[inline(never)]
    fn eval_predicate_set_expr(
        &mut self,
        var: &str,
        domain: Option<&Expr>,
        predicate: &PredicateClause,
    ) -> EvalResult {
        let dom_val = match domain {
            Some(d) => {
                let v = self.eval_value(d)?;
                sets::require_set(self, &v, Some(d.span))?;
                v
            }
            None => Value::UniversalSet,
        };
        let mut fields = BTreeMap::new();
        fields.insert(var.to_string(), dom_val);
        let pred_comp = self.build_predicate_lambda(&fields, predicate)?;
        let shape = Rc::new(Shape {
            fields,
            predicate: Some(pred_comp),
        });
        Ok(Completion::Value(Value::PredicateSet(Rc::new(
            PredicateSet { shape },
        ))))
    }

    #[inline(never)]
    fn eval_enum_def_expr(
        &mut self,
        origin: crate::syntax::OriginId,
        symbols: &[String],
        span: Span,
    ) -> EvalResult {
        let mut set = BTreeSet::new();
        for sym in symbols {
            if !set.insert(sym.clone()) {
                return Err(self.trap_error(format!("duplicate enum symbol `{sym}`"), Some(span)));
            }
        }
        Ok(Completion::Value(Value::Nature(Nature::Enum(Rc::new(
            EnumDef {
                origin,
                symbols: set,
            },
        )))))
    }

    #[inline(never)]
    fn eval_struct_def_expr(
        &mut self,
        origin: crate::syntax::OriginId,
        slots: &[ast::StructSlot],
        predicate: Option<&PredicateClause>,
    ) -> EvalResult {
        let mut field_map = BTreeMap::new();
        for s in slots {
            if field_map.contains_key(&s.name) {
                return Err(self.trap_error(
                    format!("duplicate slot `{}` in struct", s.name),
                    Some(s.span),
                ));
            }
            let c = self.eval_value(&s.constraint)?;
            sets::require_set(self, &c, Some(s.constraint.span))?;
            field_map.insert(s.name.clone(), c);
        }
        let mut defaults_map = BTreeMap::new();
        for s in slots {
            if let Some(d_expr) = &s.default {
                let d_val = self.eval_value(d_expr)?;
                let c = field_map.get(&s.name).unwrap();
                self.stability.push(StabilityMode::Strict);
                let ok = sets::belongs(self, &d_val, c, Some(d_expr.span));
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
        }
        let pred_comp = match predicate {
            Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
            None => None,
        };
        let shape = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        let param_order: Vec<String> = slots
            .iter()
            .filter(|s| s.is_pos)
            .map(|s| s.name.clone())
            .collect();
        let def = Rc::new(StructDef::standard_with_order(
            origin,
            shape,
            Rc::new(Record(defaults_map)),
            param_order,
        ));
        Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
    }

    fn eval_struct_descriptor_unvalidated(
        &mut self,
        slots: &[ast::StructSlot],
        predicate: Option<&PredicateClause>,
    ) -> Result<(Rc<Shape>, Rc<Record>, Vec<String>), Signal> {
        let mut field_map = BTreeMap::new();
        let mut param_order = Vec::new();
        for s in slots {
            if field_map.contains_key(&s.name) {
                return Err(self.trap_error(
                    format!("duplicate slot `{}` in struct", s.name),
                    Some(s.span),
                ));
            }
            let c = self.eval_value(&s.constraint)?;
            sets::require_set(self, &c, Some(s.constraint.span))?;
            field_map.insert(s.name.clone(), c);
            if s.is_pos {
                param_order.push(s.name.clone());
            }
        }
        let mut defaults_map = BTreeMap::new();
        for s in slots {
            if let Some(d_expr) = &s.default {
                let d_val = self.eval_value(d_expr)?;
                defaults_map.insert(s.name.clone(), d_val);
            }
        }
        let pred_comp = match predicate {
            Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
            None => None,
        };
        let shape = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        Ok((shape, Rc::new(Record(defaults_map)), param_order))
    }

    fn is_behavioral_callable_constraint(&self, c: &Value) -> bool {
        match c {
            Value::Signature(_) => true,
            Value::Trait(tr) => self
                .registry
                .callable_trait
                .as_ref()
                .is_some_and(|ct| crate::model::same::same_trait(tr, ct)),
            Value::ComposedSet(cs) => match cs.as_ref() {
                ComposedSet::Intersection(a, b) => {
                    self.is_behavioral_callable_constraint(a)
                        && self.is_behavioral_callable_constraint(b)
                }
                _ => false,
            },
            other => self
                .env
                .globals
                .get("_pure_fn")
                .is_some_and(|b| same(other, &b.value)),
        }
    }

    fn build_inline_result_behavioral_constraint(
        comp: &crate::model::Computation,
        result_constraint: ResultConstraint,
    ) -> Value {
        let ps = comp
            .try_param_space()
            .expect("target user lambda always has param_space");
        let pd = comp
            .try_param_defaults()
            .unwrap_or_else(|| Rc::new(Record::empty()));
        let po = comp.try_param_order().unwrap_or_default();
        let base_sig = Value::Signature(Rc::new(Signature {
            input: ps.clone(),
            param_order: po.clone(),
            result: Some(result_constraint.clone()),
        }));
        if matches!(result_constraint, ResultConstraint::Dependent(_))
            || pd.0.is_empty()
            || ps.predicate.is_some()
        {
            return base_sig;
        }
        let mut required_fields = BTreeMap::new();
        for (k, v) in &ps.fields {
            if !pd.0.contains_key(k) {
                required_fields.insert(k.clone(), v.clone());
            }
        }
        if required_fields.len() == ps.fields.len() {
            return base_sig;
        }
        // Longest prefix of `po` whose labels all belong to `required_fields`.
        let req_order: Vec<String> = po
            .iter()
            .take_while(|label| required_fields.contains_key(*label))
            .cloned()
            .collect();
        let req_sig = Value::Signature(Rc::new(Signature {
            input: Rc::new(Shape {
                fields: required_fields,
                predicate: None,
            }),
            param_order: req_order,
            result: Some(result_constraint),
        }));
        Value::ComposedSet(Rc::new(ComposedSet::Intersection(base_sig, req_sig)))
    }

    #[inline(never)]
    fn eval_mutual_expr(
        &mut self,
        origin: crate::syntax::OriginId,
        entries: &[ast::MutualEntry],
        free_vars: &[String],
        span: Span,
    ) -> EvalResult {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum EntryKind {
            StructNature,
            Lambda,
            Set,
        }

        enum KnotHandle {
            Struct(Rc<StructDef>),
            Lambda(Rc<crate::model::Computation>),
            Set(Rc<crate::model::RecursiveSet>),
        }

        enum Phase1Desc {
            Struct(Rc<Shape>, Rc<Record>, Vec<String>),
            Lambda(Option<Value>, Rc<crate::model::Computation>),
            Set(Option<Value>, Value),
        }

        // 0. Static entry classification.
        let mut kinds = Vec::with_capacity(entries.len());
        for entry in entries {
            self.env.check_declaration(
                &entry.name,
                self.modules.is_boot_site(Some(entry.span)),
                Some(entry.span),
            )?;
            let kind = match &entry.value.kind {
                ExprKind::StructDef { .. } => {
                    if entry.constraint.is_some() {
                        return Err(self.trap_error(
                            format!(
                                "`_struct_nature` entry `{}` in `mutual` group must not declare a constraint",
                                entry.name
                            ),
                            Some(entry.span),
                        ));
                    }
                    EntryKind::StructNature
                }
                ExprKind::Lambda { .. } => EntryKind::Lambda,
                _ => EntryKind::Set,
            };
            kinds.push(kind);
        }

        // 1. Capture outer bindings by value and mint unresolved knots backed by a shared
        //    `MutualGroup`. Internal knots in the `mutual` frame hold `GroupRef::Weak` so
        //    captured back-references do not form strong reference cycles; external handles
        //    yielded in Step 5 are upgraded to `GroupRef::Strong`.
        let captures = Rc::new(self.capture_vars(free_vars, span)?);
        let group = Rc::new(crate::model::MutualGroup::default());
        let mut knots = Vec::with_capacity(entries.len());
        let mut knot_values = Vec::with_capacity(entries.len());

        for (index, (entry, &kind)) in entries.iter().zip(kinds.iter()).enumerate() {
            let key = crate::model::RecursiveKey {
                group_origin: origin,
                field: entry.name.clone(),
                captures: captures.clone(),
            };
            let weak_ref = crate::model::GroupRef::Weak(Rc::downgrade(&group));
            match kind {
                EntryKind::StructNature => {
                    group
                        .entries
                        .borrow_mut()
                        .push(crate::model::MutualEntrySlot::Struct {
                            body: None,
                            validating: false,
                        });
                    let def = Rc::new(StructDef::new_recursive(key, weak_ref, index));
                    knot_values.push(Value::Nature(Nature::Struct(def.clone())));
                    knots.push(KnotHandle::Struct(def));
                }
                EntryKind::Lambda => {
                    group
                        .entries
                        .borrow_mut()
                        .push(crate::model::MutualEntrySlot::Computation {
                            target: None,
                            declared_constraint: None,
                        });
                    let comp = Rc::new(crate::model::Computation::new_recursive_knot(
                        key, weak_ref, index,
                    ));
                    knot_values.push(Value::Computation(comp.clone()));
                    knots.push(KnotHandle::Lambda(comp));
                }
                EntryKind::Set => {
                    group
                        .entries
                        .borrow_mut()
                        .push(crate::model::MutualEntrySlot::Set { target: None });
                    let rs = Rc::new(crate::model::RecursiveSet::new(key, weak_ref, index));
                    knot_values.push(Value::RecursiveSet(rs.clone()));
                    knots.push(KnotHandle::Set(rs));
                }
            }
        }

        // Push fresh inner frame containing captured outer bindings and minted knots (shadowing outer names).
        self.env.push_lexical_frame(self.env.lexical_finals());
        for (cname, cval) in captures.iter() {
            let constraint = self
                .env
                .globals
                .get(cname)
                .map(|b| b.constraint.clone())
                .unwrap_or_else(|| Value::Nature(cval.nature()));
            self.env.declare_internal(
                cname.clone(),
                Binding {
                    value: cval.clone(),
                    constraint,
                    is_mut: false,
                    is_final: false,
                    is_pub: false,
                },
            );
        }
        for (entry, kval) in entries.iter().zip(knot_values.iter()) {
            self.env.declare_internal(
                entry.name.clone(),
                Binding {
                    value: kval.clone(),
                    constraint: Value::Nature(kval.nature()),
                    is_mut: false,
                    is_final: false,
                    is_pub: false,
                },
            );
        }

        let result = (|| -> Result<Value, Signal> {
            // 2. Phase 1 — Evaluate formation descriptors (pure and registry-stable).
            let pending_purity_start = self.pending_result_purity.len();
            self.pure_eval_depth += 1;
            self.result_formation_depth += 1;
            self.stability.push(StabilityMode::Strict);
            let phase1_res: Result<Vec<Phase1Desc>, Signal> = (|| {
                let mut descs = Vec::with_capacity(entries.len());
                for (entry, &kind) in entries.iter().zip(kinds.iter()) {
                    match kind {
                        EntryKind::StructNature => {
                            let ExprKind::StructDef {
                                slots, predicate, ..
                            } = &entry.value.kind
                            else {
                                unreachable!()
                            };
                            let (shape, defaults, param_order) =
                                self.eval_struct_descriptor_unvalidated(slots, predicate.as_ref())?;
                            descs.push(Phase1Desc::Struct(shape, defaults, param_order));
                        }
                        EntryKind::Set => {
                            let c_val = match &entry.constraint {
                                Some(ce) => {
                                    let v = self.eval_value(ce)?;
                                    sets::require_set(self, &v, Some(ce.span))?;
                                    Some(v)
                                }
                                None => None,
                            };
                            let rhs_val = self.eval_value(&entry.value)?;
                            sets::require_set(self, &rhs_val, Some(entry.value.span))?;
                            descs.push(Phase1Desc::Set(c_val, rhs_val));
                        }
                        EntryKind::Lambda => {
                            let c_val = match &entry.constraint {
                                Some(ce) => {
                                    let v = self.eval_value(ce)?;
                                    sets::require_set(self, &v, Some(ce.span))?;
                                    if !self.is_behavioral_callable_constraint(&v) {
                                        return Err(self.trap_error(
                                            format!(
                                                "constraint on `_lambda` entry `{}` in `mutual` group must be a behavioral callable constraint (`_Callable`, `_pure_fn`, a signature, or their intersection)",
                                                entry.name
                                            ),
                                            Some(ce.span),
                                        ));
                                    }
                                    Some(v)
                                }
                                None => None,
                            };
                            let rhs_val = self.eval_value(&entry.value)?;
                            let Value::Computation(target_comp) = rhs_val else {
                                return Err(self.trap_error(
                                    format!(
                                        "`_lambda` entry `{}` did not evaluate to a computation",
                                        entry.name
                                    ),
                                    Some(entry.value.span),
                                ));
                            };
                            descs.push(Phase1Desc::Lambda(c_val, target_comp));
                        }
                    }
                }
                Ok(descs)
            })();
            self.pure_eval_depth -= 1;
            self.result_formation_depth -= 1;
            let pending_purity = self.pending_result_purity.split_off(pending_purity_start);
            let stab_res = self.stability.finish_strict(Some(span));
            let descs = phase1_res?;
            stab_res?;

            // 3. Phase 2 — Resolve and validate structs and sets.
            for (knot, desc) in knots.iter().zip(descs.iter()) {
                match (knot, desc) {
                    (KnotHandle::Struct(def), Phase1Desc::Struct(shape, defaults, param_order)) => {
                        def.resolve_recursive(shape.clone(), defaults.clone(), param_order.clone());
                    }
                    (KnotHandle::Set(rs), Phase1Desc::Set(_, target)) => {
                        rs.resolve(target.clone());
                    }
                    _ => {}
                }
            }

            for ((entry, knot), desc) in entries.iter().zip(knots.iter()).zip(descs.iter()) {
                match (knot, desc) {
                    (KnotHandle::Struct(def), Phase1Desc::Struct(shape, defaults, _)) => {
                        def.set_validating(true);
                        let val_res: Result<(), Signal> = (|| {
                            for (slot_name, d_val) in &defaults.0 {
                                let c = shape.fields.get(slot_name).unwrap();
                                self.stability.push(StabilityMode::Strict);
                                let ok = sets::belongs(self, d_val, c, Some(entry.span));
                                let stab = self.stability.finish_strict(Some(entry.span));
                                if !ok? {
                                    return Err(self.trap_error(
                                        format!(
                                            "default value {d_val} for slot `{slot_name}` of `{}` does not belong to its constraint {c}",
                                            entry.name
                                        ),
                                        Some(entry.span),
                                    ));
                                }
                                stab?;
                            }
                            Ok(())
                        })();
                        def.set_validating(false);
                        val_res?;
                    }
                    (KnotHandle::Set(rs), Phase1Desc::Set(Some(c_val), _)) => {
                        self.stability.push(StabilityMode::Strict);
                        let ok = sets::belongs(
                            self,
                            &Value::RecursiveSet(rs.clone()),
                            c_val,
                            Some(entry.span),
                        );
                        let stab = self.stability.finish_strict(Some(entry.span));
                        if !ok? {
                            return Err(self.trap_error(
                                format!(
                                    "recursive set `{}` does not belong to declared constraint {c_val}",
                                    entry.name
                                ),
                                Some(entry.span),
                            ));
                        }
                        stab?;
                    }
                    _ => {}
                }
            }

            // 4. Phase 3 — Resolve and validate computations.
            let mut declared_constraints: Vec<Option<Value>> = Vec::with_capacity(entries.len());
            for (knot, desc) in knots.iter().zip(descs.iter()) {
                match (knot, desc) {
                    (KnotHandle::Lambda(knot_comp), Phase1Desc::Lambda(c_opt, target_comp)) => {
                        knot_comp.resolve_knot(target_comp.clone());
                        let eff_c = if let Some(c) = c_opt {
                            Some(c.clone())
                        } else if let Some(rc) = target_comp.result_constraint() {
                            Some(Self::build_inline_result_behavioral_constraint(
                                target_comp,
                                rc,
                            ))
                        } else {
                            None
                        };
                        knot_comp.set_declared_constraint(eff_c.clone());
                        declared_constraints.push(eff_c);
                    }
                    _ => declared_constraints.push(None),
                }
            }

            for (result, site) in pending_purity {
                if self.result_formation_depth > 0 {
                    self.pending_result_purity.push((result, site));
                } else if !super::analysis::is_comp_pure(self, &result) {
                    return Err(
                        self.trap_error("dependent result expression must be pure", Some(site))
                    );
                }
            }

            for ((entry, desc), eff_c) in entries
                .iter()
                .zip(descs.iter())
                .zip(declared_constraints.iter())
            {
                if let (Phase1Desc::Lambda(_, target_comp), Some(c_val)) = (desc, eff_c) {
                    if let Some(ResultConstraint::Dependent(result)) =
                        target_comp.result_constraint()
                    {
                        super::analysis::validate_recursive_dependent_result(
                            self,
                            target_comp,
                            &result,
                            Some(entry.span),
                        )?;
                    }
                    self.stability.push(StabilityMode::Strict);
                    let ok = sets::belongs(
                        self,
                        &Value::Computation(target_comp.clone()),
                        c_val,
                        Some(entry.span),
                    );
                    let stab = self.stability.finish_strict(Some(entry.span));
                    if !ok? {
                        return Err(self.trap_error(
                            format!(
                                "recursive computation `{}` does not satisfy its declared constraint {c_val}",
                                entry.name
                            ),
                            Some(entry.span),
                        ));
                    }
                    stab?;
                }
            }

            // 5. Yield record mapping each entry identifier to its strongly-rooted knot value.
            let mut out = BTreeMap::new();
            for (entry, kval) in entries.iter().zip(knot_values.into_iter()) {
                out.insert(entry.name.clone(), crate::model::upgrade_value_knots(&kval));
            }
            Ok(Value::Record(Rc::new(Record(out))))
        })();

        self.env.pop_frame();
        result.map(Completion::Value)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn eval_lambda_expr(
        &mut self,
        origin: crate::syntax::OriginId,
        params: &[ast::LambdaParam],
        param_predicate: Option<&PredicateClause>,
        result_constraint: Option<&ast::ResultClause>,
        body: &Stmt,
        free_vars: &[String],
        span: Span,
    ) -> EvalResult {
        let mut field_map = BTreeMap::new();
        let mut defaults_map = BTreeMap::new();
        let mut param_names = Vec::with_capacity(params.len());
        for p in params {
            self.env.check_declaration(
                &p.name,
                self.modules.is_boot_site(Some(p.span)),
                Some(p.span),
            )?;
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
        let param_space = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        let evaluated_result_constraint =
            self.form_result_constraint(result_constraint, &param_space)?;
        let captures = self.capture_vars(free_vars, span)?;
        let param_order: Vec<String> = params
            .iter()
            .filter(|p| p.is_pos)
            .map(|p| p.name.clone())
            .collect();
        let comp = Rc::new(crate::model::Computation::UserLambda {
            origin,
            param_space,
            param_defaults: Rc::new(Record(defaults_map)),
            param_order,
            param_names,
            captures,
            lexical_finals: self.env.lexical_finals(),
            result_constraint: evaluated_result_constraint,
            body: Rc::new(body.clone()),
        });
        Ok(Completion::Value(Value::Computation(comp)))
    }

    #[inline(never)]
    fn eval_signature_expr(
        &mut self,
        params: &[ast::SignatureParam],
        param_predicate: Option<&PredicateClause>,
        result: Option<&ast::ResultClause>,
    ) -> EvalResult {
        let mut field_map = BTreeMap::new();
        let mut param_order = Vec::new();
        for p in params {
            if field_map.contains_key(&p.name) {
                return Err(self.trap_error(
                    format!("duplicate parameter `{}` in signature", p.name),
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
            if p.is_pos {
                param_order.push(p.name.clone());
            }
        }
        let pred_comp = match param_predicate {
            Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
            None => None,
        };
        let input = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        let result = self.form_result_constraint(result, &input)?;
        Ok(Completion::Value(Value::Signature(Rc::new(Signature {
            input,
            param_order,
            result,
        }))))
    }

    fn form_result_constraint(
        &mut self,
        clause: Option<&ast::ResultClause>,
        input: &Rc<Shape>,
    ) -> Result<Option<ResultConstraint>, Signal> {
        let Some(clause) = clause else {
            return Ok(None);
        };
        if !clause.dependent {
            let value = self.eval_value(&clause.expr)?;
            sets::require_set(self, &value, Some(clause.span))?;
            return Ok(Some(ResultConstraint::Fixed(value)));
        }
        let computation = Rc::new(crate::model::Computation::UserLambda {
            origin: clause.origin,
            param_space: input.clone(),
            param_defaults: Rc::new(Record::empty()),
            param_order: Vec::new(),
            param_names: input.fields.keys().cloned().collect(),
            captures: self.capture_vars(&clause.captures, clause.span)?,
            lexical_finals: self.env.lexical_finals(),
            result_constraint: None,
            body: Rc::new(Stmt {
                span: clause.span,
                kind: StmtKind::Expr(clause.expr.clone()),
            }),
        });
        if self.result_formation_depth > 0 {
            self.pending_result_purity
                .push((computation.clone(), clause.span));
        } else if !super::analysis::is_comp_pure(self, &computation) {
            return Err(self.trap_error(
                "dependent result expression must be pure",
                Some(clause.span),
            ));
        }
        Ok(Some(ResultConstraint::Dependent(DependentResult::new(
            computation,
        ))))
    }
}

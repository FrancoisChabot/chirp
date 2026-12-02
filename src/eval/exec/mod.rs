mod defs;
mod mutual;
mod ops;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::call::{self, ResolvedCallArgs};
use crate::eval::env::Binding;
use crate::eval::stability::StabilityMode;
use crate::eval::{enumeration, sets, Completion, EvalResult, Evaluator, Signal};
use crate::model::{
    same, same_nature, ChirpInt, ChirpString, CodePoint, ComposedSet, DependentResult, EnumDef,
    EnumValue, EnumeratedSet, LabelSet, Nature, PredicateSet, RangeKind, RangeSet, Record,
    ResultConstraint, Shape, Signature, StructDef, TupleShape, Value,
};
use crate::syntax::ast::{
    self, BinaryOp, CallArgs, Expr, ExprKind, PredicateClause, Stmt, StmtKind, UnaryOp,
};

/// A struct descriptor's parts before validation: slot shape, slot defaults, and
/// positional parameter order.
type StructDescriptorParts = (Rc<Shape>, Rc<Record>, Vec<String>);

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
                                    format!(
                                        "record has no field `{}` in destructuring `let`",
                                        item.src
                                    ),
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
                                    format!(
                                        "struct has no member `{}` in destructuring `let`",
                                        item.src
                                    ),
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
                                    format!(
                                        "enum has no symbol `{}` in destructuring `let`",
                                        item.src
                                    ),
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
                for ((item, explicit_constraint), item_val) in
                    items.iter().zip(constraints).zip(extracted)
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
                    let root_val =
                        self.env
                            .get(target)
                            .map(|b| b.value.clone())
                            .ok_or_else(|| {
                                self.trap_error(
                                    format!("undefined binding `{target}`"),
                                    Some(stmt.span),
                                )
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
                check_set,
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
                let site = Some(source.span);
                if *check_set {
                    sets::require_set(self, &src_val, site)?;
                }
                let mut cursor = enumeration::start(self, &src_val, site)?;
                let mut seen = (*check_set && enumeration::tracks_set_duplicates(&src_val))
                    .then(std::collections::HashSet::new);
                while enumeration::live(self, &cursor, site)? {
                    let item = enumeration::read(self, &cursor, site)?;
                    let fact = if *check_set {
                        Some(enumeration::check_set_item(
                            self,
                            &src_val,
                            &item,
                            seen.as_mut(),
                            site,
                        )?)
                    } else {
                        None
                    };
                    self.env.push_block();
                    if let Some(fact) = fact {
                        self.env.remember(fact);
                    }
                    self.env.declare_internal(
                        var.clone(),
                        Binding {
                            constraint: Value::Nature(item.nature()),
                            value: item,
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
                                || (label.is_some() && c.label.as_deref() == label.as_deref()) => {}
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
                    cursor = enumeration::advance(self, &cursor, site)?;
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
                    Value::Seq(items) => {
                        items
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
                            })
                    }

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
            ExprKind::ParamSpace {
                params,
                param_predicate,
                ..
            } => self.eval_param_space_expr(params, param_predicate.as_ref()),
            ExprKind::SignatureArrow { lhs, rhs } => self.eval_signature_arrow_expr(lhs, rhs),
            ExprKind::ProcedureSignature { params } => self.eval_procedure_signature_expr(params),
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

    pub fn eval_stmt_as_body(&mut self, stmt: &ast::Stmt) -> EvalResult {
        self.eval_lambda_body_stmt(stmt)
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
}

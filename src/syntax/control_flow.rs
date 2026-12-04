use crate::diag::{Span, Trap};
use crate::syntax::ast::{self, CallArgs, Expr, ExprKind, Stmt, StmtKind};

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

            ExprKind::ParamSpace {
                params,
                param_predicate,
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
                Ok(())
            }

            ExprKind::SignatureArrow { lhs, rhs } => {
                self.validate_expr(lhs)?;
                self.validate_result_clause(rhs)?;
                Ok(())
            }

            ExprKind::ProcedureSignature { params } => {
                self.validate_expr(params)?;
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

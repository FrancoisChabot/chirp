use std::collections::BTreeSet;

use crate::syntax::ast::{
    CallArgs, Expr, ExprKind, Module, PredicateClause, ResultClause, Stmt, StmtKind,
};

/// Populates sorted, deduplicated `free_vars` on every `Lambda` and `PredicateClause` in `module`.
pub fn resolve_free_vars(module: &mut Module) {
    let mut ctx = FreeVarCollector {
        scopes: vec![BTreeSet::new()],
        free: Vec::new(),
    };
    for stmt in &mut module.entries {
        ctx.visit_stmt(stmt);
    }
}

struct FreeVarCollector {
    scopes: Vec<BTreeSet<String>>,
    free: Vec<BTreeSet<String>>,
}

impl FreeVarCollector {
    fn push_scope(&mut self) {
        self.scopes.push(BTreeSet::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declare(&mut self, name: &str) {
        if let Some(top) = self.scopes.last_mut() {
            top.insert(name.to_string());
        }
    }

    fn is_locally_bound(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.contains(name))
    }

    fn record_ref(&mut self, name: &str) {
        if !self.is_locally_bound(name) {
            if let Some(top_free) = self.free.last_mut() {
                top_free.insert(name.to_string());
            }
        }
    }

    fn visit_stmt(&mut self, stmt: &mut Stmt) {
        match &mut stmt.kind {
            StmtKind::Let {
                name,
                constraint,
                init,
                ..
            } => {
                if let Some(c) = constraint {
                    self.visit_expr(c);
                }
                self.visit_expr(init);
                self.declare(name);
            }

            StmtKind::LetDestructure { items, init, .. } => {
                for item in &mut *items {
                    if let Some(c) = &mut item.constraint {
                        self.visit_expr(c);
                    }
                }
                self.visit_expr(init);
                for item in items {
                    self.declare(&item.local);
                }
            }

            StmtKind::Assign {
                target,
                path,
                value,
                ..
            } => {
                self.record_ref(target);
                for seg in path {
                    if let crate::syntax::ast::PathSegment::Index(idx) = seg {
                        self.visit_expr(idx);
                    }
                }
                self.visit_expr(value);
            }

            StmtKind::Expr(e) => self.visit_expr(e),
            StmtKind::Block { entries, .. } => {
                self.push_scope();
                for s in entries {
                    self.visit_stmt(s);
                }
                self.pop_scope();
            }

            StmtKind::While { cond, body, .. } => {
                self.visit_expr(cond);
                self.push_scope();
                self.visit_stmt(body);
                self.pop_scope();
            }

            StmtKind::Impl(imp) => {
                self.visit_expr(&mut imp.trait_expr);
                self.visit_expr(&mut imp.target_expr);
                for entry in &mut imp.entries {
                    self.visit_expr(&mut entry.value);
                }
            }

            StmtKind::For {
                var, source, body, ..
            } => {
                self.visit_expr(source);
                self.push_scope();
                self.declare(var);
                self.visit_stmt(body);
                self.pop_scope();
            }

            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.visit_expr(cond);
                self.push_scope();
                self.visit_stmt(then_branch);
                self.pop_scope();
                if let Some(el) = else_branch {
                    self.push_scope();
                    self.visit_stmt(el);
                    self.pop_scope();
                }
            }

            StmtKind::Match { subject, arms } => {
                self.visit_expr(subject);
                for arm in arms {
                    self.visit_expr(&mut arm.selector);
                    self.push_scope();
                    self.visit_stmt(&mut arm.body);
                    self.pop_scope();
                }
            }
        }
    }

    fn visit_predicate_clause(&mut self, bound_names: &[String], clause: &mut PredicateClause) {
        // Save outer local scopes so we isolate the predicate's own bound names cleanly
        // and only record names not in `bound_names`.
        let saved_scopes = std::mem::take(&mut self.scopes);
        let mut pred_scope = BTreeSet::new();
        for n in bound_names {
            pred_scope.insert(n.clone());
        }
        self.scopes.push(pred_scope);
        self.free.push(BTreeSet::new());

        self.visit_expr(&mut clause.expr);

        let captured = self.free.pop().unwrap_or_default();
        self.scopes = saved_scopes;

        clause.free_vars = captured.iter().cloned().collect();

        // Propagate any free vars not bound in the enclosing local scope outward.
        for name in captured {
            self.record_ref(&name);
        }
    }

    fn visit_result_clause(&mut self, params: &[String], clause: &mut ResultClause) {
        // Resolve the expression in isolation to distinguish free parameter uses
        // from declarations and bindings inside nested forms.
        let outer_scopes = std::mem::replace(&mut self.scopes, vec![BTreeSet::new()]);
        self.free.push(BTreeSet::new());
        self.visit_expr(&mut clause.expr);
        let free = self.free.pop().unwrap();
        self.scopes = outer_scopes;

        clause.dependent = free.iter().any(|name| params.contains(name));
        clause.captures = free
            .into_iter()
            .filter(|name| !params.contains(name))
            .collect();
        for name in &clause.captures {
            self.record_ref(name);
        }
    }

    fn visit_expr(&mut self, expr: &mut Expr) {
        match &mut expr.kind {
            ExprKind::Ident(name) => self.record_ref(name),
            ExprKind::LabelSet(_)
            | ExprKind::IntLit(_)
            | ExprKind::CharLit(_)
            | ExprKind::StringLit(_) => {}
            ExprKind::Unary { expr, .. } => self.visit_expr(expr),
            ExprKind::Binary { left, right, .. } => {
                self.visit_expr(left);
                self.visit_expr(right);
            }
            ExprKind::Member { object, .. } => self.visit_expr(object),
            ExprKind::Index { object, index } => {
                self.visit_expr(object);
                self.visit_expr(index);
            }
            ExprKind::Call { callee, args } => {
                self.visit_expr(callee);
                match args {
                    CallArgs::Empty => {}
                    CallArgs::Named(fields) => {
                        for f in fields {
                            self.visit_expr(&mut f.value);
                        }
                    }

                    CallArgs::Positional { unnamed, named } => {
                        for arg in unnamed {
                            self.visit_expr(arg);
                        }
                        for f in named {
                            self.visit_expr(&mut f.value);
                        }
                    }

                    CallArgs::Spread { base, overrides } => {
                        self.visit_expr(base);
                        for f in overrides {
                            self.visit_expr(&mut f.value);
                        }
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
                self.visit_expr(lhs);
                self.visit_expr(callee);
                for arg in unnamed {
                    self.visit_expr(arg);
                }
                for f in named {
                    self.visit_expr(&mut f.value);
                }
            }

            ExprKind::EnumeratedSet(items)
            | ExprKind::TupleLit(items)
            | ExprKind::TupleShapeExpr(items) => {
                for item in items {
                    self.visit_expr(item);
                }
            }

            ExprKind::RecordLit(fields) => {
                for f in fields {
                    self.visit_expr(&mut f.value);
                }
            }

            ExprKind::RecordUpdate { base, overrides } => {
                self.visit_expr(base);
                for f in overrides {
                    self.visit_expr(&mut f.value);
                }
            }

            ExprKind::PredicateSet {
                var,
                domain,
                predicate,
            } => {
                if let Some(d) = domain {
                    self.visit_expr(d);
                }
                self.visit_predicate_clause(std::slice::from_ref(var), predicate);
            }

            ExprKind::StructDef {
                slots, predicate, ..
            } => {
                let mut names = Vec::with_capacity(slots.len());
                for s in slots {
                    self.visit_expr(&mut s.constraint);
                    if let Some(d) = &mut s.default {
                        self.visit_expr(d);
                    }
                    names.push(s.name.clone());
                }
                if let Some(p) = predicate {
                    self.visit_predicate_clause(&names, p);
                }
            }

            ExprKind::TraitDef(td) => {
                let saved_scopes = std::mem::take(&mut self.scopes);
                let mut trait_scope = BTreeSet::new();
                trait_scope.insert(td.self_param.clone());
                self.scopes.push(trait_scope);
                self.free.push(BTreeSet::new());

                let mut names = Vec::with_capacity(td.slots.len());
                for s in &mut td.slots {
                    self.visit_expr(&mut s.constraint);
                    if let Some(d) = &mut s.default {
                        self.visit_expr(d);
                    }
                    names.push(s.name.clone());
                }
                if let Some(p) = &mut td.predicate {
                    self.visit_predicate_clause(&names, p);
                }

                let captured = self.free.pop().unwrap_or_default();
                self.scopes = saved_scopes;

                td.free_vars = captured.iter().cloned().collect();
                for name in captured {
                    self.record_ref(&name);
                }
            }

            ExprKind::EnumDef { .. } => {}
            ExprKind::ShapeExpr { fields, predicate } => {
                let mut names = Vec::with_capacity(fields.len());
                for f in fields {
                    self.visit_expr(&mut f.constraint);
                    names.push(f.name.clone());
                }
                if let Some(p) = predicate {
                    self.visit_predicate_clause(&names, p);
                }
            }

            ExprKind::Lambda {
                params,
                param_predicate,
                result_constraint,
                body,
                free_vars,
                ..
            } => {
                let mut param_names = Vec::with_capacity(params.len());
                for p in params {
                    if let Some(c) = &mut p.constraint {
                        self.visit_expr(c);
                    }
                    if let Some(d) = &mut p.default {
                        self.visit_expr(d);
                    }
                    param_names.push(p.name.clone());
                }
                if let Some(p) = param_predicate {
                    self.visit_predicate_clause(&param_names, p);
                }
                if let Some(rc) = result_constraint {
                    self.visit_result_clause(&param_names, rc);
                }

                // Body runs in a fresh lexical scope containing only the lambda's parameters.
                let saved_scopes = std::mem::take(&mut self.scopes);
                let mut lambda_scope = BTreeSet::new();
                for name in param_names {
                    lambda_scope.insert(name);
                }
                self.scopes.push(lambda_scope);
                self.free.push(BTreeSet::new());

                self.visit_stmt(body);

                let captured = self.free.pop().unwrap_or_default();
                self.scopes = saved_scopes;

                *free_vars = captured.iter().cloned().collect();
                for name in captured {
                    self.record_ref(&name);
                }
            }

            ExprKind::ParamSpace {
                params,
                param_predicate,
                ..
            } => {
                let mut param_names = Vec::with_capacity(params.len());
                for p in params {
                    if let Some(c) = &mut p.constraint {
                        self.visit_expr(c);
                    }
                    if let Some(d) = &mut p.default {
                        self.visit_expr(d);
                    }
                    param_names.push(p.name.clone());
                }
                if let Some(p) = param_predicate {
                    self.visit_predicate_clause(&param_names, p);
                }
            }

            ExprKind::SignatureArrow { lhs, rhs } => {
                if let ExprKind::ParamSpace {
                    params,
                    param_predicate,
                    grouped: false,
                } = &mut lhs.kind
                {
                    let mut param_names = Vec::with_capacity(params.len());
                    for p in params {
                        if let Some(c) = &mut p.constraint {
                            self.visit_expr(c);
                        }
                        if let Some(d) = &mut p.default {
                            self.visit_expr(d);
                        }
                        param_names.push(p.name.clone());
                    }
                    if let Some(p) = param_predicate {
                        self.visit_predicate_clause(&param_names, p);
                    }
                    self.visit_result_clause(&param_names, rhs);
                } else {
                    self.visit_expr(lhs);
                    self.visit_expr(&mut rhs.expr);
                }
            }

            ExprKind::ProcedureSignature { params } => {
                self.visit_expr(params);
            }

            ExprKind::Mutual(m) => {
                let saved_scopes = std::mem::take(&mut self.scopes);
                let mut mutual_scope = BTreeSet::new();
                for entry in m.entries.iter() {
                    mutual_scope.insert(entry.name.clone());
                }
                self.scopes.push(mutual_scope);
                self.free.push(BTreeSet::new());

                for entry in &mut m.entries {
                    if let Some(c) = &mut entry.constraint {
                        self.visit_expr(c);
                    }
                    self.visit_expr(&mut entry.value);
                }

                let captured = self.free.pop().unwrap_or_default();
                self.scopes = saved_scopes;

                m.free_vars = captured.iter().cloned().collect();
                for name in captured {
                    self.record_ref(&name);
                }
            }

            ExprKind::DoBlock {
                constraint,
                entries,
                tail,
                ..
            } => {
                if let Some(c) = constraint {
                    self.visit_expr(c);
                }
                self.push_scope();
                for s in entries {
                    self.visit_stmt(s);
                }
                if let Some(t) = tail {
                    self.visit_expr(t);
                }
                self.pop_scope();
            }

            ExprKind::Return { value } | ExprKind::Break { value, .. } => {
                if let Some(v) = value {
                    self.visit_expr(v);
                }
            }

            ExprKind::Continue { .. } => {}
            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                self.visit_expr(cond);
                self.visit_expr(then_expr);
                self.visit_expr(else_expr);
            }

            ExprKind::MatchExpr { subject, arms } => {
                self.visit_expr(subject);
                for arm in arms {
                    self.visit_expr(&mut arm.selector);
                    self.visit_expr(&mut arm.body);
                }
            }
        }
    }
}

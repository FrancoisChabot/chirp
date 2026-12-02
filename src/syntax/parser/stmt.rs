use super::*;

impl<'a> Parser<'a> {
    pub(super) fn parse_statement(&mut self) -> Result<ParsedStmt, Trap> {
        match self.peek_kind() {
            TokenKind::Let => self.parse_let(false),
            TokenKind::While => self.parse_while(),
            TokenKind::For => self.parse_for(),
            TokenKind::Impl => self.parse_impl_statement(),
            TokenKind::Do => match self.parse_do()? {
                ParsedStmt::Expr(expr) => {
                    Ok(ParsedStmt::Expr(self.continue_expr_from_primary(expr)?))
                }
                action @ ParsedStmt::Action { .. } => Ok(action),
            },
            TokenKind::If => match self.parse_if()? {
                ParsedStmt::Expr(expr) => {
                    Ok(ParsedStmt::Expr(self.continue_expr_from_primary(expr)?))
                }
                action @ ParsedStmt::Action { .. } => Ok(action),
            },
            TokenKind::Match => match self.parse_match()? {
                ParsedStmt::Expr(expr) => {
                    Ok(ParsedStmt::Expr(self.continue_expr_from_primary(expr)?))
                }
                action @ ParsedStmt::Action { .. } => Ok(action),
            },
            TokenKind::Ident(_) if self.peek_assign_lvalue().is_some() => {
                let op = self.peek_assign_lvalue().unwrap();
                let (target, start_sp) = self.expect_ident()?;
                let mut path = Vec::new();
                loop {
                    if self.eat(&TokenKind::Dot) {
                        let (field, _) = self.expect_ident()?;
                        path.push(PathSegment::Field(field));
                    } else if self.eat(&TokenKind::LBracket) {
                        let idx = self.parse_expression()?;
                        self.expect(&TokenKind::RBracket)?;
                        path.push(PathSegment::Index(idx));
                    } else {
                        break;
                    }
                }
                self.bump(); // `=`, `+=`, `-=`, `*=`, `/=`, or `%=`
                let value = self.parse_expression()?;
                let span = start_sp.merge(value.span);
                Ok(ParsedStmt::Action {
                    stmt: Stmt {
                        span,
                        kind: StmtKind::Assign {
                            target,
                            path,
                            op,
                            value,
                        },
                    },
                    brace_ended: false,
                })
            }

            _ => {
                let expr = self.parse_expression()?;
                Ok(ParsedStmt::Expr(expr))
            }
        }
    }

    pub(super) fn parse_control_body(&mut self) -> Result<ParsedStmt, Trap> {
        match self.peek_kind() {
            TokenKind::LBrace => self.parse_braced_block(None, None, None),
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(),
            TokenKind::For => self.parse_for(),
            TokenKind::Match => self.parse_match(),
            TokenKind::Do => self.parse_do(),
            other => Err(Trap::error(
                format!(
                    "expected control body (`{{ ... }}`, `if`, `while`, `for`, `match`, or `do`), found {}",
                    other.description()
                ),
                Some(self.peek().span),
            )),
        }
    }

    fn peek_assign_lvalue(&self) -> Option<Option<BinaryOp>> {
        if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
            return None;
        }
        let mut offset = 1;
        loop {
            match self.peek_n(offset).kind {
                TokenKind::Dot if matches!(self.peek_n(offset + 1).kind, TokenKind::Ident(_)) => {
                    offset += 2;
                }
                TokenKind::LBracket => {
                    offset += 1;
                    let mut depth = 1usize;
                    while depth > 0 {
                        match self.peek_n(offset).kind {
                            TokenKind::LBracket => {
                                depth += 1;
                                offset += 1;
                            }
                            TokenKind::RBracket => {
                                depth -= 1;
                                offset += 1;
                            }
                            TokenKind::Eof => return None,
                            _ => offset += 1,
                        }
                    }
                }

                _ => break,
            }
        }
        let op = match self.peek_n(offset).kind {
            TokenKind::Eq => None,
            TokenKind::PlusEq => Some(BinaryOp::Add),
            TokenKind::MinusEq => Some(BinaryOp::Sub),
            TokenKind::StarEq => Some(BinaryOp::Mul),
            TokenKind::SlashEq => Some(BinaryOp::Div),
            TokenKind::PercentEq => Some(BinaryOp::Mod),
            _ => return None,
        };
        Some(op)
    }

    pub(super) fn parse_let(&mut self, top_level: bool) -> Result<ParsedStmt, Trap> {
        let start = self.expect(&TokenKind::Let)?;
        let modifiers = self.parse_modifiers()?;
        if modifiers.is_pub && !top_level {
            return Err(Trap::error(
                "`pub` declarations require module top level",
                Some(start),
            ));
        }

        if self.at(&TokenKind::LBrace) {
            if modifiers.is_mut {
                return Err(Trap::error(
                    "`mut` modifier must be placed on individual destructured items inside `{ ... }`",
                    Some(self.peek().span),
                ));
            }
            return self.parse_let_destructure(start, modifiers);
        }

        let (name, name_sp) = self.expect_ident()?;
        if self.at(&TokenKind::LParen) {
            if modifiers.is_mut {
                return Err(Trap::error(
                    "`mut` modifier is not allowed on a named function declaration",
                    Some(name_sp),
                ));
            }

            let (params, param_predicate, params_sp) = self.parse_parameter_list()?;
            let result_constraint = self.parse_opt_result_constraint()?;
            let origin = self.fresh_origin();
            let (body, brace_ended) = if self.eat(&TokenKind::FatArrow) {
                (self.parse_statement()?.into_stmt(), false)
            } else {
                (self.parse_control_body()?.into_stmt(), true)
            };

            let init_span = params_sp.merge(body.span);
            let span = start.merge(body.span);
            let init = Expr {
                span: init_span,
                kind: ExprKind::Lambda {
                    origin,
                    params,
                    param_predicate,
                    result_constraint,
                    body: Box::new(body),
                    free_vars: Vec::new(),
                },
            };

            return Ok(ParsedStmt::Action {
                stmt: Stmt {
                    span,
                    kind: StmtKind::Let {
                        modifiers,
                        name,
                        constraint: None,
                        init,
                    },
                },
                brace_ended,
            });
        }

        let constraint = if self.eat(&TokenKind::Colon) {
            Some(self.parse_expression()?)
        } else {
            None
        };
        if modifiers.is_mut && constraint.is_none() {
            return Err(Trap::error(
                format!(
                    "mutable binding `{name}` requires an explicit constraint annotation `: C`"
                ),
                Some(name_sp),
            ));
        }

        self.expect(&TokenKind::Eq)?;
        let init = self.parse_expression()?;
        let span = start.merge(init.span);

        Ok(ParsedStmt::Action {
            stmt: Stmt {
                span,
                kind: StmtKind::Let {
                    modifiers,
                    name,
                    constraint,
                    init,
                },
            },
            brace_ended: false,
        })
    }

    fn parse_let_destructure(
        &mut self,
        start: Span,
        modifiers: Modifiers,
    ) -> Result<ParsedStmt, Trap> {
        let lbrace_sp = self.expect(&TokenKind::LBrace)?;
        if self.at(&TokenKind::RBrace) {
            return Err(Trap::error(
                "destructuring `let { ... }` requires at least one item",
                Some(lbrace_sp),
            ));
        }
        let mut items = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            let item_start = self.peek().span;
            let (src, is_mut, local, mut item_end) = if self.eat(&TokenKind::Mut) {
                let (name, sp) = self.expect_ident()?;
                (name.clone(), true, name, sp)
            } else {
                let (first, first_sp) = self.expect_ident()?;
                if self.eat(&TokenKind::Eq) {
                    let is_mut = self.eat(&TokenKind::Mut);
                    let (local, local_sp) = self.expect_ident()?;
                    (first, is_mut, local, local_sp)
                } else {
                    (first.clone(), false, first, first_sp)
                }
            };
            if is_mut && modifiers.is_pub {
                return Err(Trap::error(
                    "`mut` cannot be combined with `pub` in destructuring `let`",
                    Some(item_start.merge(item_end)),
                ));
            }
            let constraint = if self.eat(&TokenKind::Colon) {
                let c = self.parse_expression()?;
                item_end = c.span;
                Some(c)
            } else {
                None
            };
            if is_mut && constraint.is_none() {
                return Err(Trap::error(
                    format!(
                        "mutable destructuring binding `{local}` requires an explicit constraint annotation `: C`"
                    ),
                    Some(item_start.merge(item_end)),
                ));
            }
            items.push(DestructureItem {
                span: item_start.merge(item_end),
                src,
                local,
                is_mut,
                constraint,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace)?;
        self.expect(&TokenKind::Eq)?;
        let init = self.parse_expression()?;
        let span = start.merge(init.span);
        Ok(ParsedStmt::Action {
            stmt: Stmt {
                span,
                kind: StmtKind::LetDestructure {
                    modifiers,
                    items,
                    init,
                },
            },
            brace_ended: false,
        })
    }

    fn parse_modifiers(&mut self) -> Result<Modifiers, Trap> {
        let mut mods = Modifiers::default();
        if self.eat(&TokenKind::Mut) {
            mods.is_mut = true;
            return Ok(mods);
        }
        if self.eat(&TokenKind::Pub) {
            mods.is_pub = true;
            if self.eat(&TokenKind::Final) {
                mods.is_final = true;
            } else if self.at(&TokenKind::Mut) {
                return Err(Trap::error(
                    "`pub mut` is not a valid binding modifier combination",
                    Some(self.peek().span),
                ));
            }
            return Ok(mods);
        }
        if self.eat(&TokenKind::Final) {
            mods.is_final = true;
            if self.at(&TokenKind::Pub) || self.at(&TokenKind::Mut) {
                return Err(Trap::error(
                    "`pub` must precede `final` in `let` modifiers",
                    Some(self.peek().span),
                ));
            }
        }
        Ok(mods)
    }

    fn parse_opt_label(&mut self) -> Option<String> {
        if let TokenKind::Label(_) = self.peek_kind() {
            if let TokenKind::Label(ref name) = self.bump().kind {
                return Some(name.clone());
            }
        }
        None
    }

    pub(super) fn parse_while(&mut self) -> Result<ParsedStmt, Trap> {
        let start = self.expect(&TokenKind::While)?;
        let label = self.parse_opt_label();
        self.expect(&TokenKind::LParen)?;
        let cond = self.parse_expression()?;
        self.expect(&TokenKind::RParen)?;
        let body = self.parse_control_body()?;
        let span = start.merge(body.span());
        Ok(ParsedStmt::Action {
            stmt: Stmt {
                span,
                kind: StmtKind::While {
                    label,
                    cond,
                    body: Box::new(body.into_stmt()),
                },
            },
            brace_ended: true,
        })
    }

    pub(super) fn parse_for(&mut self) -> Result<ParsedStmt, Trap> {
        let start = self.expect(&TokenKind::For)?;
        let label = self.parse_opt_label();
        self.expect(&TokenKind::LParen)?;
        let (var, _) = self.expect_ident()?;
        let check_set = !self.eat(&TokenKind::InCollection);
        if check_set {
            self.expect(&TokenKind::In)?;
        }
        let source = self.parse_expression()?;
        self.expect(&TokenKind::RParen)?;
        let body = self.parse_control_body()?;
        let span = start.merge(body.span());
        Ok(ParsedStmt::Action {
            stmt: Stmt {
                span,
                kind: StmtKind::For {
                    label,
                    var,
                    check_set,
                    source,
                    body: Box::new(body.into_stmt()),
                },
            },
            brace_ended: true,
        })
    }

    pub(super) fn parse_do(&mut self) -> Result<ParsedStmt, Trap> {
        let start = self.expect(&TokenKind::Do)?;
        let label = self.parse_opt_label();
        let constraint = if self.eat(&TokenKind::Colon) {
            Some(Box::new(self.parse_or()?))
        } else {
            None
        };
        self.parse_braced_block(Some(start), label, constraint)
    }

    pub(super) fn parse_braced_block(
        &mut self,
        prefix_start: Option<Span>,
        label: Option<String>,
        constraint: Option<Box<Expr>>,
    ) -> Result<ParsedStmt, Trap> {
        let lbrace = self.expect(&TokenKind::LBrace)?;
        let start = prefix_start.unwrap_or(lbrace);
        let mut entries = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            if self.at_eof() {
                return Err(Trap::error(
                    "unterminated block; expected `}`",
                    Some(self.peek().span),
                ));
            }
            let parsed = self.parse_statement()?;
            if self.eat(&TokenKind::Semi) {
                entries.push(parsed.into_stmt());
                continue;
            }
            if self.at(&TokenKind::RBrace) {
                let end = self.expect(&TokenKind::RBrace)?;
                let span = start.merge(end);
                return match parsed {
                    ParsedStmt::Expr(expr) => Ok(ParsedStmt::Expr(Expr {
                        span,
                        kind: ExprKind::DoBlock {
                            label,
                            constraint,
                            entries,
                            tail: Some(Box::new(expr)),
                        },
                    })),
                    ParsedStmt::Action {
                        stmt,
                        brace_ended: true,
                    } => {
                        entries.push(stmt);
                        let is_value_do = constraint.is_some()
                            || label
                                .as_deref()
                                .is_some_and(|l| stmts_have_targeted_value_break(&entries, l));
                        if is_value_do {
                            Ok(ParsedStmt::Expr(Expr {
                                span,
                                kind: ExprKind::DoBlock {
                                    label,
                                    constraint,
                                    entries,
                                    tail: None,
                                },
                            }))
                        } else {
                            Ok(ParsedStmt::Action {
                                stmt: Stmt {
                                    span,
                                    kind: StmtKind::Block { label, entries },
                                },
                                brace_ended: true,
                            })
                        }
                    }

                    ParsedStmt::Action {
                        stmt,
                        brace_ended: false,
                    } => Err(Trap::error(
                        "expected `;` after statement in block",
                        Some(stmt.span),
                    )),
                };
            }
            if let ParsedStmt::Action {
                stmt,
                brace_ended: true,
            } = parsed
            {
                entries.push(stmt);
                continue;
            }
            return Err(Trap::error(
                format!(
                    "expected `;` or `}}`, found {}",
                    self.peek_kind().description()
                ),
                Some(self.peek().span),
            ));
        }

        let end = self.expect(&TokenKind::RBrace)?;
        let span = start.merge(end);
        let is_value_do = constraint.is_some()
            || label
                .as_deref()
                .is_some_and(|l| stmts_have_targeted_value_break(&entries, l));
        if is_value_do {
            Ok(ParsedStmt::Expr(Expr {
                span,
                kind: ExprKind::DoBlock {
                    label,
                    constraint,
                    entries,
                    tail: None,
                },
            }))
        } else {
            Ok(ParsedStmt::Action {
                stmt: Stmt {
                    span,
                    kind: StmtKind::Block { label, entries },
                },
                brace_ended: true,
            })
        }
    }

    pub(super) fn parse_if(&mut self) -> Result<ParsedStmt, Trap> {
        let start = self.expect(&TokenKind::If)?;
        self.expect(&TokenKind::LParen)?;
        let cond = self.parse_expression()?;
        self.expect(&TokenKind::RParen)?;
        let then_parsed = self.parse_control_body()?;

        if !self.eat(&TokenKind::Else) {
            let span = start.merge(then_parsed.span());
            return Ok(ParsedStmt::Action {
                stmt: Stmt {
                    span,
                    kind: StmtKind::If {
                        cond,
                        then_branch: Box::new(then_parsed.into_stmt()),
                        else_branch: None,
                    },
                },
                brace_ended: true,
            });
        }

        let else_parsed = self.parse_control_body()?;
        let span = start.merge(else_parsed.span());
        match (then_parsed, else_parsed) {
            (ParsedStmt::Expr(then_expr), ParsedStmt::Expr(else_expr)) => {
                Ok(ParsedStmt::Expr(Expr {
                    span,
                    kind: ExprKind::IfExpr {
                        cond: Box::new(cond),
                        then_expr: Box::new(then_expr),
                        else_expr: Box::new(else_expr),
                    },
                }))
            }

            (then_p, else_p) => {
                let brace_ended = then_p.is_brace_ended_action() && else_p.is_brace_ended_action();
                Ok(ParsedStmt::Action {
                    stmt: Stmt {
                        span,
                        kind: StmtKind::If {
                            cond,
                            then_branch: Box::new(then_p.into_stmt()),
                            else_branch: Some(Box::new(else_p.into_stmt())),
                        },
                    },
                    brace_ended,
                })
            }
        }
    }

    pub(super) fn parse_match(&mut self) -> Result<ParsedStmt, Trap> {
        let start = self.expect(&TokenKind::Match)?;
        self.expect(&TokenKind::LParen)?;
        let subject = self.parse_expression()?;
        self.expect(&TokenKind::RParen)?;
        self.expect(&TokenKind::LBrace)?;

        let mut arms: Vec<(Span, Expr, ParsedStmt)> = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            if self.at_eof() {
                return Err(Trap::error(
                    "unterminated `match` expression; expected `}`",
                    Some(self.peek().span),
                ));
            }
            let sel_start = self.peek().span;
            let selector = self.parse_or()?;
            self.expect(&TokenKind::FatArrow)?;
            let body = self.parse_statement()?;
            let arm_span = sel_start.merge(body.span());
            arms.push((arm_span, selector, body));

            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace)?;
        if arms.is_empty() {
            return Err(Trap::error(
                "`match` must have at least one arm",
                Some(start.merge(end)),
            ));
        }

        let all_exprs = arms
            .iter()
            .all(|(_, _, b)| matches!(b, ParsedStmt::Expr(_)));
        let span = start.merge(end);

        if all_exprs {
            let expr_arms = arms
                .into_iter()
                .map(|(arm_sp, selector, b)| match b {
                    ParsedStmt::Expr(expr) => MatchExprArm {
                        span: arm_sp,
                        selector,
                        body: expr,
                    },
                    _ => unreachable!(),
                })
                .collect();
            Ok(ParsedStmt::Expr(Expr {
                span,
                kind: ExprKind::MatchExpr {
                    subject: Box::new(subject),
                    arms: expr_arms,
                },
            }))
        } else {
            let stmt_arms = arms
                .into_iter()
                .map(|(arm_sp, selector, b)| MatchStmtArm {
                    span: arm_sp,
                    selector,
                    body: b.into_stmt(),
                })
                .collect();
            Ok(ParsedStmt::Action {
                stmt: Stmt {
                    span,
                    kind: StmtKind::Match {
                        subject,
                        arms: stmt_arms,
                    },
                },
                brace_ended: true,
            })
        }
    }

    fn parse_impl_statement(&mut self) -> Result<ParsedStmt, Trap> {
        let start = self.expect(&TokenKind::Impl)?;
        let trait_expr = self.parse_or()?;
        self.expect(&TokenKind::For)?;
        let target_expr = self.parse_or()?;
        self.expect(&TokenKind::LBrace)?;
        let mut entries = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            entries.push(self.parse_record_entry()?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace)?;
        Ok(ParsedStmt::Action {
            stmt: Stmt {
                span: start.merge(end),
                kind: StmtKind::Impl(Box::new(ImplStmt {
                    trait_expr,
                    target_expr,
                    entries,
                })),
            },
            brace_ended: true,
        })
    }
}

pub(super) fn stmt_into_value_expr(stmt: Stmt) -> Result<Expr, Span> {
    let span = stmt.span;
    match stmt.kind {
        StmtKind::Expr(e) => Ok(e),
        StmtKind::Block { label, entries } => Ok(Expr {
            span,
            kind: ExprKind::DoBlock {
                label,
                constraint: None,
                entries,
                tail: None,
            },
        }),
        StmtKind::If {
            cond,
            then_branch,
            else_branch: Some(else_branch),
        } => {
            let then_expr = stmt_into_value_expr(*then_branch)?;
            let else_expr = stmt_into_value_expr(*else_branch)?;
            Ok(Expr {
                span,
                kind: ExprKind::IfExpr {
                    cond: Box::new(cond),
                    then_expr: Box::new(then_expr),
                    else_expr: Box::new(else_expr),
                },
            })
        }

        StmtKind::Match { subject, arms } => {
            let mut expr_arms = Vec::with_capacity(arms.len());
            for arm in arms {
                let body = stmt_into_value_expr(arm.body)?;
                expr_arms.push(MatchExprArm {
                    span: arm.span,
                    selector: arm.selector,
                    body,
                });
            }
            Ok(Expr {
                span,
                kind: ExprKind::MatchExpr {
                    subject: Box::new(subject),
                    arms: expr_arms,
                },
            })
        }

        _ => Err(span),
    }
}

fn stmts_have_targeted_value_break(stmts: &[Stmt], label: &str) -> bool {
    stmts
        .iter()
        .any(|s| stmt_has_targeted_value_break(s, label))
}

fn stmt_has_targeted_value_break(stmt: &Stmt, label: &str) -> bool {
    match &stmt.kind {
        StmtKind::Let {
            constraint, init, ..
        } => {
            constraint
                .as_ref()
                .is_some_and(|c| expr_has_targeted_value_break(c, label))
                || expr_has_targeted_value_break(init, label)
        }

        StmtKind::LetDestructure { items, init, .. } => {
            items.iter().any(|i| {
                i.constraint
                    .as_ref()
                    .is_some_and(|c| expr_has_targeted_value_break(c, label))
            }) || expr_has_targeted_value_break(init, label)
        }

        StmtKind::Assign { path, value, .. } => {
            path.iter().any(|seg| match seg {
                PathSegment::Field(_) => false,
                PathSegment::Index(idx) => expr_has_targeted_value_break(idx, label),
            }) || expr_has_targeted_value_break(value, label)
        }

        StmtKind::Expr(e) => expr_has_targeted_value_break(e, label),
        StmtKind::Block {
            label: inner_lbl,
            entries,
        } => {
            if inner_lbl.as_deref() == Some(label) {
                false
            } else {
                stmts_have_targeted_value_break(entries, label)
            }
        }

        StmtKind::While {
            label: inner_lbl,
            cond,
            body,
        } => {
            expr_has_targeted_value_break(cond, label)
                || (inner_lbl.as_deref() != Some(label)
                    && stmt_has_targeted_value_break(body, label))
        }

        StmtKind::For {
            label: inner_lbl,
            source,
            body,
            ..
        } => {
            expr_has_targeted_value_break(source, label)
                || (inner_lbl.as_deref() != Some(label)
                    && stmt_has_targeted_value_break(body, label))
        }

        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_has_targeted_value_break(cond, label)
                || stmt_has_targeted_value_break(then_branch, label)
                || else_branch
                    .as_ref()
                    .is_some_and(|e| stmt_has_targeted_value_break(e, label))
        }

        StmtKind::Match { subject, arms } => {
            expr_has_targeted_value_break(subject, label)
                || arms.iter().any(|a| {
                    expr_has_targeted_value_break(&a.selector, label)
                        || stmt_has_targeted_value_break(&a.body, label)
                })
        }

        StmtKind::Impl(imp) => {
            expr_has_targeted_value_break(&imp.trait_expr, label)
                || expr_has_targeted_value_break(&imp.target_expr, label)
                || imp
                    .entries
                    .iter()
                    .any(|e| expr_has_targeted_value_break(&e.value, label))
        }
    }
}

fn expr_has_targeted_value_break(expr: &Expr, label: &str) -> bool {
    match &expr.kind {
        ExprKind::Break {
            label: Some(l),
            value: Some(_),
        } if l == label => true,
        ExprKind::Break { value, .. } | ExprKind::Return { value } => value
            .as_ref()
            .is_some_and(|v| expr_has_targeted_value_break(v, label)),
        ExprKind::Continue { .. }
        | ExprKind::Ident(_)
        | ExprKind::LabelSet(_)
        | ExprKind::IntLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::EnumDef { .. }
        | ExprKind::Lambda { .. } => false,
        ExprKind::ParamSpace { params, .. } => params.iter().any(|p| {
            p.constraint
                .as_ref()
                .is_some_and(|c| expr_has_targeted_value_break(c, label))
                || p.default
                    .as_ref()
                    .is_some_and(|d| expr_has_targeted_value_break(d, label))
        }),
        ExprKind::SignatureArrow { lhs, rhs } => {
            expr_has_targeted_value_break(lhs, label)
                || (!rhs.dependent && expr_has_targeted_value_break(&rhs.expr, label))
        }
        ExprKind::ProcedureSignature { params } => expr_has_targeted_value_break(params, label),
        ExprKind::Unary { expr: inner, .. } => expr_has_targeted_value_break(inner, label),
        ExprKind::Binary { left, right, .. } => {
            expr_has_targeted_value_break(left, label)
                || expr_has_targeted_value_break(right, label)
        }
        ExprKind::Member { object, .. } => expr_has_targeted_value_break(object, label),
        ExprKind::Index { object, index } => {
            expr_has_targeted_value_break(object, label)
                || expr_has_targeted_value_break(index, label)
        }
        ExprKind::Call { callee, args } => {
            expr_has_targeted_value_break(callee, label)
                || match args {
                    CallArgs::Empty => false,
                    CallArgs::Named(fs) => fs
                        .iter()
                        .any(|f| expr_has_targeted_value_break(&f.value, label)),
                    CallArgs::Positional { unnamed, named } => {
                        unnamed
                            .iter()
                            .any(|e| expr_has_targeted_value_break(e, label))
                            || named
                                .iter()
                                .any(|f| expr_has_targeted_value_break(&f.value, label))
                    }

                    CallArgs::Spread { base, overrides } => {
                        expr_has_targeted_value_break(base, label)
                            || overrides
                                .iter()
                                .any(|f| expr_has_targeted_value_break(&f.value, label))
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
            expr_has_targeted_value_break(lhs, label)
                || expr_has_targeted_value_break(callee, label)
                || unnamed
                    .iter()
                    .any(|e| expr_has_targeted_value_break(e, label))
                || named
                    .iter()
                    .any(|f| expr_has_targeted_value_break(&f.value, label))
        }

        ExprKind::EnumeratedSet(items)
        | ExprKind::TupleLit(items)
        | ExprKind::TupleShapeExpr(items) => items
            .iter()
            .any(|e| expr_has_targeted_value_break(e, label)),
        ExprKind::RecordLit(fs) => fs
            .iter()
            .any(|f| expr_has_targeted_value_break(&f.value, label)),
        ExprKind::RecordUpdate { base, overrides } => {
            expr_has_targeted_value_break(base, label)
                || overrides
                    .iter()
                    .any(|f| expr_has_targeted_value_break(&f.value, label))
        }

        ExprKind::PredicateSet { domain, .. } => domain
            .as_ref()
            .is_some_and(|d| expr_has_targeted_value_break(d, label)),
        ExprKind::StructDef { slots, .. } => slots.iter().any(|s| {
            expr_has_targeted_value_break(&s.constraint, label)
                || s.default
                    .as_ref()
                    .is_some_and(|d| expr_has_targeted_value_break(d, label))
        }),
        ExprKind::TraitDef(td) => td.slots.iter().any(|s| {
            expr_has_targeted_value_break(&s.constraint, label)
                || s.default
                    .as_ref()
                    .is_some_and(|d| expr_has_targeted_value_break(d, label))
        }),
        ExprKind::ShapeExpr { fields, .. } => fields
            .iter()
            .any(|f| expr_has_targeted_value_break(&f.constraint, label)),
        ExprKind::Mutual(m) => m.entries.iter().any(|e| {
            e.constraint
                .as_ref()
                .is_some_and(|c| expr_has_targeted_value_break(c, label))
                || expr_has_targeted_value_break(&e.value, label)
        }),
        ExprKind::DoBlock {
            label: inner_lbl,
            constraint,
            entries,
            tail,
        } => {
            constraint
                .as_ref()
                .is_some_and(|c| expr_has_targeted_value_break(c, label))
                || (inner_lbl.as_deref() != Some(label)
                    && (stmts_have_targeted_value_break(entries, label)
                        || tail
                            .as_ref()
                            .is_some_and(|t| expr_has_targeted_value_break(t, label))))
        }

        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_has_targeted_value_break(cond, label)
                || expr_has_targeted_value_break(then_expr, label)
                || expr_has_targeted_value_break(else_expr, label)
        }

        ExprKind::MatchExpr { subject, arms } => {
            expr_has_targeted_value_break(subject, label)
                || arms.iter().any(|a| {
                    expr_has_targeted_value_break(&a.selector, label)
                        || expr_has_targeted_value_break(&a.body, label)
                })
        }
    }
}

#[allow(dead_code)]
fn can_start_expr(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Ident(_)
            | TokenKind::Dot
            | TokenKind::Integer(_)
            | TokenKind::Char(_)
            | TokenKind::String(_)
            | TokenKind::LParen
            | TokenKind::LBrace
            | TokenKind::Struct
            | TokenKind::Enum
            | TokenKind::Has
            | TokenKind::Fn
            | TokenKind::Mutual
            | TokenKind::Do
            | TokenKind::If
            | TokenKind::Match
            | TokenKind::Tilde
            | TokenKind::Bang
            | TokenKind::Minus
            | TokenKind::ThinArrow
            | TokenKind::EqEq
            | TokenKind::BangEq
            | TokenKind::Lt
            | TokenKind::Le
            | TokenKind::Gt
            | TokenKind::Ge
    )
}

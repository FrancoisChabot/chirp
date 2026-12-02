use super::*;

impl<'a> Parser<'a> {
    // ---- Expressions (Pratt / precedence climbing) ----

    pub(super) fn continue_expr_from_primary(&mut self, primary: Expr) -> Result<Expr, Trap> {
        let lhs = self.parse_postfix_from(primary)?;
        let lhs = self.parse_product_from(lhs)?;
        let lhs = self.parse_sum_from(lhs)?;
        let lhs = self.parse_range_from(lhs)?;
        let lhs = self.parse_intersection_from(lhs)?;
        let lhs = self.parse_union_from(lhs)?;
        let lhs = self.parse_sig_arrow_from(lhs)?;
        let lhs = self.parse_pipe_from(lhs)?;
        let lhs = self.parse_comparison_from(lhs)?;
        let lhs = self.parse_and_from(lhs)?;
        self.parse_or_from(lhs)
    }

    fn can_start_expr(&self) -> bool {
        !matches!(
            self.peek_kind(),
            TokenKind::Semi
                | TokenKind::Comma
                | TokenKind::RBrace
                | TokenKind::RParen
                | TokenKind::RBracket
                | TokenKind::Else
                | TokenKind::Eof
        )
    }

    fn parse_jump_expr(&mut self) -> Result<Expr, Trap> {
        match self.peek_kind() {
            TokenKind::Return => {
                let start = self.bump().span;
                if self.can_start_expr() {
                    let val = self.parse_expression()?;
                    let span = start.merge(val.span);
                    Ok(Expr {
                        span,
                        kind: ExprKind::Return {
                            value: Some(Box::new(val)),
                        },
                    })
                } else {
                    Ok(Expr {
                        span: start,
                        kind: ExprKind::Return { value: None },
                    })
                }
            }

            TokenKind::Break => {
                let start = self.bump().span;
                let mut end = start;
                let label = if let TokenKind::Label(_) = self.peek_kind() {
                    let tok = self.bump();
                    end = tok.span;
                    if let TokenKind::Label(ref name) = tok.kind {
                        Some(name.clone())
                    } else {
                        unreachable!()
                    }
                } else {
                    None
                };
                let value = if label.is_some() && self.can_start_expr() {
                    let val = self.parse_expression()?;
                    end = val.span;
                    Some(Box::new(val))
                } else {
                    None
                };
                Ok(Expr {
                    span: start.merge(end),
                    kind: ExprKind::Break { label, value },
                })
            }

            TokenKind::Continue => {
                let start = self.bump().span;
                let mut end = start;
                let label = if let TokenKind::Label(_) = self.peek_kind() {
                    let tok = self.bump();
                    end = tok.span;
                    if let TokenKind::Label(ref name) = tok.kind {
                        Some(name.clone())
                    } else {
                        unreachable!()
                    }
                } else {
                    None
                };
                Ok(Expr {
                    span: start.merge(end),
                    kind: ExprKind::Continue { label },
                })
            }

            _ => unreachable!(),
        }
    }

    fn token_after_fn_parens(&self) -> Option<&TokenKind> {
        if self.peek_n(0).kind != TokenKind::Fn || self.peek_n(1).kind != TokenKind::LParen {
            return None;
        }
        // `fn((...))` is always a procedure signature, never a lambda parameter list.
        if self.peek_n(2).kind == TokenKind::LParen {
            return None;
        }
        let mut i = 2;
        let mut depth = 1usize;
        loop {
            match self.peek_n(i).kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(&self.peek_n(i + 1).kind);
                    }
                }
                TokenKind::Eof => return None,
                _ => {}
            }
            i += 1;
        }
    }

    fn is_lambda_start(&self) -> bool {
        if self.in_result_constraint {
            return false;
        }
        matches!(
            self.token_after_fn_parens(),
            Some(
                TokenKind::FatArrow
                    | TokenKind::Colon
                    | TokenKind::LBrace
                    | TokenKind::If
                    | TokenKind::Match
                    | TokenKind::While
                    | TokenKind::For
                    | TokenKind::Do
            )
        )
    }

    fn is_control_lambda_start(&self) -> bool {
        if self.in_result_constraint {
            return false;
        }
        matches!(
            self.token_after_fn_parens(),
            Some(
                TokenKind::Colon
                    | TokenKind::LBrace
                    | TokenKind::If
                    | TokenKind::Match
                    | TokenKind::While
                    | TokenKind::For
                    | TokenKind::Do
            )
        )
    }

    pub(super) fn parse_expression(&mut self) -> Result<Expr, Trap> {
        match self.peek_kind() {
            TokenKind::Fn if self.is_lambda_start() => self.parse_lambda_expr_in_expr_pos(),
            TokenKind::Return | TokenKind::Break | TokenKind::Continue => self.parse_jump_expr(),
            _ => self.parse_or(),
        }
    }

    fn parse_lambda_expr_in_expr_pos(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Fn)?;
        let (params, param_predicate, _) = self.parse_parameter_list()?;
        let result_constraint = self.parse_opt_result_constraint()?;
        let origin = self.fresh_origin();
        if self.eat(&TokenKind::FatArrow) {
            let body = self.parse_statement()?.into_stmt();
            let span = start.merge(body.span);
            Ok(Expr {
                span,
                kind: ExprKind::Lambda {
                    origin,
                    params,
                    param_predicate,
                    result_constraint,
                    body: Box::new(body),
                    free_vars: Vec::new(),
                },
            })
        } else {
            let body = self.parse_control_body()?.into_stmt();
            let span = start.merge(body.span);
            let lambda_expr = Expr {
                span,
                kind: ExprKind::Lambda {
                    origin,
                    params,
                    param_predicate,
                    result_constraint,
                    body: Box::new(body),
                    free_vars: Vec::new(),
                },
            };
            self.continue_expr_from_primary(lambda_expr)
        }
    }

    pub(super) fn parse_or(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_and()?;
        self.parse_or_from(lhs)
    }

    fn parse_or_from(&mut self, mut lhs: Expr) -> Result<Expr, Trap> {
        while self.eat(&TokenKind::OrOr) {
            let rhs = self.parse_and()?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                span,
                kind: ExprKind::Binary {
                    op: BinaryOp::Or,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_comparison()?;
        self.parse_and_from(lhs)
    }

    fn parse_and_from(&mut self, mut lhs: Expr) -> Result<Expr, Trap> {
        while self.eat(&TokenKind::AndAnd) {
            let rhs = self.parse_comparison()?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                span,
                kind: ExprKind::Binary {
                    op: BinaryOp::And,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
            };
        }
        Ok(lhs)
    }

    fn parse_comparison(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_pipe()?;
        self.parse_comparison_from(lhs)
    }

    fn parse_comparison_from(&mut self, lhs: Expr) -> Result<Expr, Trap> {
        let op = match self.peek_kind() {
            TokenKind::EqEq => BinaryOp::Eq,
            TokenKind::BangEq => BinaryOp::Ne,
            TokenKind::Lt => BinaryOp::Lt,
            TokenKind::Le => BinaryOp::Le,
            TokenKind::Gt => BinaryOp::Gt,
            TokenKind::Ge => BinaryOp::Ge,
            TokenKind::In => BinaryOp::In,
            TokenKind::NotIn => BinaryOp::NotIn,
            _ => return Ok(lhs),
        };
        self.bump();
        let rhs = self.parse_pipe()?;
        let span = lhs.span.merge(rhs.span);
        Ok(Expr {
            span,
            kind: ExprKind::Binary {
                op,
                left: Box::new(lhs),
                right: Box::new(rhs),
            },
        })
    }

    fn parse_pipe(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_sig_arrow()?;
        self.parse_pipe_from(lhs)
    }

    fn parse_pipe_from(&mut self, mut lhs: Expr) -> Result<Expr, Trap> {
        while self.eat(&TokenKind::PipeGt) {
            let rhs = self.parse_sig_arrow()?;
            let span = lhs.span.merge(rhs.span);
            let rhs_span = rhs.span;
            let (callee, unnamed, named, is_call_form) = match rhs.kind {
                ExprKind::Call { callee, args } if callee.span.start == rhs_span.start => {
                    match args {
                        CallArgs::Empty => (callee, Vec::new(), Vec::new(), true),
                        CallArgs::Named(fields) => (callee, Vec::new(), fields, true),
                        CallArgs::Positional { unnamed, named } => (callee, unnamed, named, true),
                        CallArgs::Spread { .. } => {
                            return Err(Trap::error(
                                "cannot combine `|>` with a record spread",
                                Some(rhs_span),
                            ));
                        }
                    }
                }

                _ => (Box::new(rhs), Vec::new(), Vec::new(), false),
            };
            lhs = Expr {
                span,
                kind: ExprKind::Pipe {
                    lhs: Box::new(lhs),
                    callee,
                    unnamed,
                    named,
                    is_call_form,
                },
            };
        }
        Ok(lhs)
    }

    fn parse_sig_arrow(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_union()?;
        self.parse_sig_arrow_from(lhs)
    }

    fn parse_sig_arrow_from(&mut self, lhs: Expr) -> Result<Expr, Trap> {
        if self.eat(&TokenKind::ThinArrow) {
            let origin = self.fresh_origin();
            let rhs_expr = self.parse_sig_arrow()?;
            let span = lhs.span.merge(rhs_expr.span);
            Ok(Expr {
                span,
                kind: ExprKind::SignatureArrow {
                    lhs: Box::new(lhs),
                    rhs: Box::new(ResultClause::new(origin, rhs_expr)),
                },
            })
        } else {
            Ok(lhs)
        }
    }

    fn parse_union(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_intersection()?;
        self.parse_union_from(lhs)
    }

    fn parse_union_from(&mut self, mut lhs: Expr) -> Result<Expr, Trap> {
        loop {
            let op = match self.peek_kind() {
                TokenKind::Union => BinaryOp::Union,
                TokenKind::Backslash => BinaryOp::Diff,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_intersection()?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
            };
        }
        Ok(lhs)
    }

    fn parse_intersection(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_range()?;
        self.parse_intersection_from(lhs)
    }

    fn parse_intersection_from(&mut self, mut lhs: Expr) -> Result<Expr, Trap> {
        while self.eat(&TokenKind::Intersect) {
            let rhs = self.parse_range()?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                span,
                kind: ExprKind::Binary {
                    op: BinaryOp::Intersect,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
            };
        }
        Ok(lhs)
    }

    fn parse_range(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_sum()?;
        self.parse_range_from(lhs)
    }

    fn parse_range_from(&mut self, lhs: Expr) -> Result<Expr, Trap> {
        let op = match self.peek_kind() {
            TokenKind::DotDot => BinaryOp::RangeHalf,
            TokenKind::DotDotEq => BinaryOp::RangeClosed,
            _ => return Ok(lhs),
        };
        self.bump();
        let rhs = self.parse_sum()?;
        let span = lhs.span.merge(rhs.span);
        Ok(Expr {
            span,
            kind: ExprKind::Binary {
                op,
                left: Box::new(lhs),
                right: Box::new(rhs),
            },
        })
    }

    fn parse_sum(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_product()?;
        self.parse_sum_from(lhs)
    }

    fn parse_sum_from(&mut self, mut lhs: Expr) -> Result<Expr, Trap> {
        loop {
            let op = match self.peek_kind() {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_product()?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
            };
        }
        Ok(lhs)
    }

    fn parse_product(&mut self) -> Result<Expr, Trap> {
        let lhs = self.parse_prefix()?;
        self.parse_product_from(lhs)
    }

    fn parse_product_from(&mut self, mut lhs: Expr) -> Result<Expr, Trap> {
        loop {
            let op = match self.peek_kind() {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Mod,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_prefix()?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                span,
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
            };
        }
        Ok(lhs)
    }

    fn parse_prefix(&mut self) -> Result<Expr, Trap> {
        let op = match self.peek_kind() {
            TokenKind::Tilde => UnaryOp::Complement,
            TokenKind::Bang => UnaryOp::Not,
            TokenKind::Minus => UnaryOp::Neg,
            TokenKind::At => UnaryOp::DerefSet,
            TokenKind::Star => UnaryOp::Deref,
            TokenKind::EqEq => UnaryOp::CmpEq,
            TokenKind::BangEq => UnaryOp::CmpNe,
            TokenKind::Lt => UnaryOp::CmpLt,
            TokenKind::Le => UnaryOp::CmpLe,
            TokenKind::Gt => UnaryOp::CmpGt,
            TokenKind::Ge => UnaryOp::CmpGe,
            _ => return self.parse_postfix(),
        };
        let start = self.bump().span;
        let inner = self.parse_prefix()?;
        let span = start.merge(inner.span);
        Ok(Expr {
            span,
            kind: ExprKind::Unary {
                op,
                expr: Box::new(inner),
            },
        })
    }

    fn parse_postfix(&mut self) -> Result<Expr, Trap> {
        let expr = self.parse_primary()?;
        self.parse_postfix_from(expr)
    }

    fn parse_postfix_from(&mut self, mut expr: Expr) -> Result<Expr, Trap> {
        loop {
            if self.eat(&TokenKind::Dot) {
                let (field, field_sp) = self.expect_ident()?;
                let span = expr.span.merge(field_sp);
                expr = Expr {
                    span,
                    kind: ExprKind::Member {
                        object: Box::new(expr),
                        field,
                    },
                };
            } else if self.eat(&TokenKind::LBracket) {
                let index = self.parse_expression()?;
                let end = self.expect(&TokenKind::RBracket)?;
                let span = expr.span.merge(end);
                expr = Expr {
                    span,
                    kind: ExprKind::Index {
                        object: Box::new(expr),
                        index: Box::new(index),
                    },
                };
            } else if self.eat(&TokenKind::LParen) {
                let (args, end) = self.parse_arguments()?;
                let span = expr.span.merge(end);
                expr = Expr {
                    span,
                    kind: ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    },
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn is_argument_label(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::Ident(_) | TokenKind::Trait | TokenKind::Impl
        )
    }

    fn expect_argument_label(&mut self) -> Result<(String, Span), Trap> {
        match self.peek_kind().clone() {
            TokenKind::Ident(s) => Ok((s, self.bump().span)),
            TokenKind::Trait => Ok(("trait".to_string(), self.bump().span)),
            TokenKind::Impl => Ok(("impl".to_string(), self.bump().span)),
            other => Err(Trap::error(
                format!("expected identifier, found {}", other.description()),
                Some(self.peek().span),
            )),
        }
    }

    fn parse_arguments(&mut self) -> Result<(CallArgs, Span), Trap> {
        if self.at(&TokenKind::RParen) {
            let end = self.expect(&TokenKind::RParen)?;
            return Ok((CallArgs::Empty, end));
        }
        if self.eat(&TokenKind::DotDotDot) {
            let base = self.parse_expression()?;
            let mut overrides = Vec::new();
            if self.eat(&TokenKind::Comma) {
                while !self.at(&TokenKind::RParen) {
                    let (name, name_sp) = self.expect_argument_label()?;
                    self.expect(&TokenKind::Eq)?;
                    let value = self.parse_expression()?;
                    let span = name_sp.merge(value.span);
                    overrides.push(FieldAssign { span, name, value });
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
            }
            let end = self.expect(&TokenKind::RParen)?;
            return Ok((
                CallArgs::Spread {
                    base: Box::new(base),
                    overrides,
                },
                end,
            ));
        }
        if Self::is_argument_label(self.peek_kind()) && matches!(self.peek_n(1).kind, TokenKind::Eq)
        {
            let mut fields = Vec::new();
            while !self.at(&TokenKind::RParen) {
                let (name, name_sp) = self.expect_argument_label()?;
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expression()?;
                let span = name_sp.merge(value.span);
                fields.push(FieldAssign { span, name, value });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            let end = self.expect(&TokenKind::RParen)?;
            Ok((CallArgs::Named(fields), end))
        } else {
            let mut unnamed = Vec::new();
            let mut named = Vec::new();
            while !self.at(&TokenKind::RParen) {
                if self.at(&TokenKind::DotDotDot) {
                    return Err(Trap::error(
                        "cannot combine positional arguments with a record spread",
                        Some(self.peek().span),
                    ));
                }
                if Self::is_argument_label(self.peek_kind())
                    && matches!(self.peek_n(1).kind, TokenKind::Eq)
                {
                    while !self.at(&TokenKind::RParen) {
                        let (name, name_sp) = self.expect_argument_label()?;
                        self.expect(&TokenKind::Eq)?;
                        let value = self.parse_expression()?;
                        let span = name_sp.merge(value.span);
                        named.push(FieldAssign { span, name, value });
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    break;
                }
                unnamed.push(self.parse_expression()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            let end = self.expect(&TokenKind::RParen)?;
            Ok((CallArgs::Positional { unnamed, named }, end))
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, Trap> {
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                let span = self.bump().span;
                Ok(Expr {
                    span,
                    kind: ExprKind::Ident(name),
                })
            }

            TokenKind::Dot => {
                let dot_sp = self.bump().span;
                let (name, name_sp) = self.expect_ident()?;
                Ok(Expr {
                    span: dot_sp.merge(name_sp),
                    kind: ExprKind::LabelSet(name),
                })
            }

            TokenKind::Integer(digits) => {
                let span = self.bump().span;
                Ok(Expr {
                    span,
                    kind: ExprKind::IntLit(digits),
                })
            }

            TokenKind::Char(ch) => {
                let span = self.bump().span;
                Ok(Expr {
                    span,
                    kind: ExprKind::CharLit(ch),
                })
            }

            TokenKind::String(s) => {
                let span = self.bump().span;
                Ok(Expr {
                    span,
                    kind: ExprKind::StringLit(s),
                })
            }

            TokenKind::LParen => self.parse_paren_or_param_space(),

            TokenKind::Fn if self.is_control_lambda_start() => self.parse_control_lambda_literal(),
            TokenKind::Fn => self.parse_procedure_signature_expr(),
            TokenKind::LBrace => self.parse_braced_literal(),
            TokenKind::LBracket => self.parse_tuple_lit(),
            TokenKind::Struct => self.parse_struct_def(),
            TokenKind::Enum => self.parse_enum_def(),
            TokenKind::Has => self.parse_shape_expr(),
            TokenKind::Trait => self.parse_trait_def(),
            TokenKind::Mutual => self.parse_mutual_expr(),
            TokenKind::Do => match self.parse_do()? {
                ParsedStmt::Expr(expr) => Ok(expr),
                ParsedStmt::Action { stmt, .. } => match stmt.kind {
                    StmtKind::Block { label, entries } => Ok(Expr {
                        span: stmt.span,
                        kind: ExprKind::DoBlock {
                            label,
                            constraint: None,
                            entries,
                            tail: None,
                        },
                    }),
                    _ => Err(Trap::error(
                        "expected an expression, found a statement `do` block",
                        Some(stmt.span),
                    )),
                },
            },
            TokenKind::If => match self.parse_if()? {
                ParsedStmt::Expr(expr) => Ok(expr),
                ParsedStmt::Action { stmt, .. } => {
                    stmt_into_value_expr(stmt).map_err(|sp| {
                        Trap::error(
                            "expected an expression, found an `if` statement without a value in both branches",
                            Some(sp),
                        )
                    })
                }
            },
            TokenKind::Match => match self.parse_match()? {
                ParsedStmt::Expr(expr) => Ok(expr),
                ParsedStmt::Action { stmt, .. } => stmt_into_value_expr(stmt).map_err(|sp| {
                    Trap::error(
                        "expected an expression, found a statement `match`",
                        Some(sp),
                    )
                }),
            },
            other => Err(Trap::error(
                format!("expected expression, found {}", other.description()),
                Some(self.peek().span),
            )),
        }
    }

    pub(super) fn parse_parameter_list(
        &mut self,
    ) -> Result<(Vec<LambdaParam>, Option<PredicateClause>, Span), Trap> {
        let start = self.expect(&TokenKind::LParen)?;
        let mut params: Vec<LambdaParam> = Vec::new();
        let mut param_predicate: Option<PredicateClause> = None;

        if !self.at(&TokenKind::RParen) {
            loop {
                if self.at(&TokenKind::Pipe) {
                    return Err(Trap::error(
                        "parameter list predicate requires at least one parameter",
                        Some(self.peek().span),
                    ));
                }
                let pos_sp = if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "pos")
                    && matches!(self.peek_n(1).kind, TokenKind::Ident(_))
                {
                    Some(self.bump().span)
                } else {
                    None
                };
                let (name, name_sp) = self.expect_ident()?;
                let constraint = if self.eat(&TokenKind::Colon) {
                    Some(self.parse_expression()?)
                } else {
                    None
                };
                let default = if self.eat(&TokenKind::Eq) {
                    Some(self.parse_expression()?)
                } else {
                    None
                };
                let start_sp = pos_sp.unwrap_or(name_sp);
                let end_sp = default
                    .as_ref()
                    .map(|e| e.span)
                    .or_else(|| constraint.as_ref().map(|e| e.span))
                    .unwrap_or(name_sp);
                params.push(LambdaParam {
                    span: start_sp.merge(end_sp),
                    is_pos: pos_sp.is_some(),
                    name,
                    constraint,
                    default,
                });

                if self.eat(&TokenKind::Comma) {
                    if self.at(&TokenKind::RParen) || self.at(&TokenKind::Pipe) {
                        break;
                    }
                } else {
                    break;
                }
            }

            if self.at(&TokenKind::Pipe) {
                param_predicate = Some(self.parse_predicate_clause()?);
            }
        }

        let end = self.expect(&TokenKind::RParen)?;
        Ok((params, param_predicate, start.merge(end)))
    }

    pub(super) fn parse_opt_result_constraint(
        &mut self,
    ) -> Result<Option<Box<ResultClause>>, Trap> {
        if self.eat(&TokenKind::Colon) {
            let origin = self.fresh_origin();
            let prev = self.in_result_constraint;
            self.in_result_constraint = true;
            let res = self.parse_or();
            self.in_result_constraint = prev;
            Ok(Some(Box::new(ResultClause::new(origin, res?))))
        } else {
            Ok(None)
        }
    }

    fn parse_control_lambda_literal(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Fn)?;
        let (params, param_predicate, _) = self.parse_parameter_list()?;
        let result_constraint = self.parse_opt_result_constraint()?;
        if self.at(&TokenKind::FatArrow) {
            return Err(Trap::error(
                "arrow-bodied lambda must be parenthesized here (use `(fn(...) => ...)`)",
                Some(self.peek().span),
            ));
        }
        let origin = self.fresh_origin();
        let body = self.parse_control_body()?.into_stmt();
        let span = start.merge(body.span);
        Ok(Expr {
            span,
            kind: ExprKind::Lambda {
                origin,
                params,
                param_predicate,
                result_constraint,
                body: Box::new(body),
                free_vars: Vec::new(),
            },
        })
    }

    fn is_param_space_start(&self) -> bool {
        if self.peek_n(0).kind != TokenKind::LParen {
            return false;
        }
        match &self.peek_n(1).kind {
            TokenKind::RParen => true,
            TokenKind::Ident(s)
                if s == "pos" && matches!(self.peek_n(2).kind, TokenKind::Ident(_)) =>
            {
                true
            }
            TokenKind::Ident(_) => matches!(
                self.peek_n(2).kind,
                TokenKind::Colon | TokenKind::Comma | TokenKind::Pipe | TokenKind::Eq
            ),
            _ => false,
        }
    }

    fn parse_paren_or_param_space(&mut self) -> Result<Expr, Trap> {
        if self.is_param_space_start() {
            return self.parse_param_space_expr();
        }
        let start = self.expect(&TokenKind::LParen)?;
        let mut inner = self.parse_expression()?;
        let end = self.expect(&TokenKind::RParen)?;
        if let ExprKind::ParamSpace { grouped, .. } = &mut inner.kind {
            *grouped = true;
        }
        Ok(Expr {
            span: start.merge(end),
            kind: inner.kind,
        })
    }

    fn parse_param_space_expr(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::LParen)?;
        let mut params: Vec<LambdaParam> = Vec::new();
        let mut param_predicate: Option<PredicateClause> = None;
        let mut saw_comma = false;

        if !self.at(&TokenKind::RParen) {
            loop {
                if self.at(&TokenKind::Pipe) {
                    return Err(Trap::error(
                        "parameter space predicate requires at least one parameter",
                        Some(self.peek().span),
                    ));
                }
                let pos_sp = if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "pos")
                    && matches!(self.peek_n(1).kind, TokenKind::Ident(_))
                {
                    Some(self.bump().span)
                } else {
                    None
                };
                let (name, name_sp) = self.expect_ident()?;
                let constraint = if self.eat(&TokenKind::Colon) {
                    Some(self.parse_expression()?)
                } else {
                    None
                };
                let default = if self.eat(&TokenKind::Eq) {
                    Some(self.parse_expression()?)
                } else {
                    None
                };
                let start_sp = pos_sp.unwrap_or(name_sp);
                let end_sp = default
                    .as_ref()
                    .map(|e| e.span)
                    .or_else(|| constraint.as_ref().map(|e| e.span))
                    .unwrap_or(name_sp);
                params.push(LambdaParam {
                    span: start_sp.merge(end_sp),
                    is_pos: pos_sp.is_some(),
                    name,
                    constraint,
                    default,
                });

                if self.eat(&TokenKind::Comma) {
                    saw_comma = true;
                    if self.at(&TokenKind::RParen) || self.at(&TokenKind::Pipe) {
                        break;
                    }
                } else {
                    break;
                }
            }

            if self.at(&TokenKind::Pipe) {
                param_predicate = Some(self.parse_predicate_clause()?);
            }
        }

        let end = self.expect(&TokenKind::RParen)?;
        let span = start.merge(end);

        // Single-item `(x = d)` is deliberately rejected to avoid assignment-in-condition typos.
        if params.len() == 1
            && !params[0].is_pos
            && params[0].constraint.is_none()
            && params[0].default.is_some()
            && !saw_comma
            && param_predicate.is_none()
        {
            return Err(Trap::error(
                "single defaulted parameter requires a constraint or `pos` (use `(x: _any = ...)` or `(pos x = ...)`)",
                Some(span),
            ));
        }

        Ok(Expr {
            span,
            kind: ExprKind::ParamSpace {
                params,
                param_predicate,
                grouped: false,
            },
        })
    }

    fn parse_procedure_signature_expr(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Fn)?;
        self.expect(&TokenKind::LParen)?;
        let params = self.parse_expression()?;
        let end = self.expect(&TokenKind::RParen)?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::ProcedureSignature {
                params: Box::new(params),
            },
        })
    }

    fn parse_braced_literal(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::LBrace)?;
        if self.at(&TokenKind::RBrace) {
            let end = self.expect(&TokenKind::RBrace)?;
            return Ok(Expr {
                span: start.merge(end),
                kind: ExprKind::EnumeratedSet(Vec::new()),
            });
        }

        // Case 0: `{ ...base [, k = v, ...] }` -> RecordUpdate
        if self.eat(&TokenKind::DotDotDot) {
            let base = self.parse_expression()?;
            let mut overrides = Vec::new();
            if self.eat(&TokenKind::Comma) {
                while !self.at(&TokenKind::RBrace) {
                    let (name, name_sp) = self.expect_argument_label()?;
                    self.expect(&TokenKind::Eq)?;
                    let value = self.parse_expression()?;
                    let span = name_sp.merge(value.span);
                    overrides.push(FieldAssign { span, name, value });
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
            }
            let end = self.expect(&TokenKind::RBrace)?;
            return Ok(Expr {
                span: start.merge(end),
                kind: ExprKind::RecordUpdate {
                    base: Box::new(base),
                    overrides,
                },
            });
        }

        if self.starts_record_entry() {
            let mut fields = Vec::new();
            while !self.at(&TokenKind::RBrace) {
                fields.push(self.parse_record_entry()?);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            let end = self.expect(&TokenKind::RBrace)?;
            return Ok(Expr {
                span: start.merge(end),
                kind: ExprKind::RecordLit(fields),
            });
        }

        // Case 2: `{ IDENT | P }` or `{ IDENT : D | P }` -> PredicateSet
        if let TokenKind::Ident(var) = self.peek_kind().clone() {
            if matches!(self.peek_n(1).kind, TokenKind::Pipe) {
                self.bump(); // ident
                let predicate = self.parse_predicate_clause()?;
                let end = self.expect(&TokenKind::RBrace)?;
                return Ok(Expr {
                    span: start.merge(end),
                    kind: ExprKind::PredicateSet {
                        var,
                        domain: None,
                        predicate,
                    },
                });
            }
            if matches!(self.peek_n(1).kind, TokenKind::Colon) {
                let checkpoint = self.pos;
                let origin_cp = self.next_origin;
                self.bump(); // ident
                self.bump(); // `:`
                let domain = self.parse_expression()?;
                if self.at(&TokenKind::Pipe) {
                    let predicate = self.parse_predicate_clause()?;
                    let end = self.expect(&TokenKind::RBrace)?;
                    return Ok(Expr {
                        span: start.merge(end),
                        kind: ExprKind::PredicateSet {
                            var,
                            domain: Some(Box::new(domain)),
                            predicate,
                        },
                    });
                }

                // Shouldn't happen in valid Chirp since `:` can't appear in enumerated set elements,
                // rewind for better error reporting if needed.
                self.pos = checkpoint;
                self.next_origin = origin_cp;
            }
        }

        // Case 3: `{ expr, ... }` -> EnumeratedSet
        let mut items = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            items.push(self.parse_expression()?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace)?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::EnumeratedSet(items),
        })
    }

    fn parse_predicate_clause(&mut self) -> Result<PredicateClause, Trap> {
        let pipe_sp = self.expect(&TokenKind::Pipe)?;
        let origin = self.fresh_origin();
        let expr = self.parse_expression()?;
        let span = pipe_sp.merge(expr.span);
        Ok(PredicateClause {
            origin,
            span,
            expr: Box::new(expr),
            free_vars: Vec::new(),
        })
    }

    fn parse_struct_body(
        &mut self,
    ) -> Result<(Vec<StructSlot>, Option<PredicateClause>, Span), Trap> {
        self.expect(&TokenKind::LBrace)?;
        let mut slots = Vec::new();
        let mut predicate = None;

        while !self.at(&TokenKind::RBrace) {
            if self.at(&TokenKind::Pipe) {
                predicate = Some(self.parse_predicate_clause()?);
                break;
            }
            let pos_sp = if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "pos")
                && matches!(self.peek_n(1).kind, TokenKind::Ident(_))
            {
                Some(self.bump().span)
            } else {
                None
            };
            let (name, name_sp) = self.expect_ident()?;
            self.expect(&TokenKind::Colon)?;
            let constraint = self.parse_expression()?;
            let default = if self.eat(&TokenKind::Eq) {
                Some(self.parse_expression()?)
            } else {
                None
            };
            let start_sp = pos_sp.unwrap_or(name_sp);
            let end_sp = default.as_ref().map(|e| e.span).unwrap_or(constraint.span);
            slots.push(StructSlot {
                span: start_sp.merge(end_sp),
                is_pos: pos_sp.is_some(),
                name,
                constraint,
                default,
            });
            if self.eat(&TokenKind::Comma) {
                if self.at(&TokenKind::Pipe) {
                    predicate = Some(self.parse_predicate_clause()?);
                    break;
                }
            } else if self.at(&TokenKind::Pipe) {
                predicate = Some(self.parse_predicate_clause()?);
                break;
            } else {
                break;
            }
        }

        let end = self.expect(&TokenKind::RBrace)?;
        Ok((slots, predicate, end))
    }

    fn parse_struct_def(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Struct)?;
        let origin = self.fresh_origin();
        let (slots, predicate, end) = self.parse_struct_body()?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::StructDef {
                origin,
                slots,
                predicate,
            },
        })
    }

    fn parse_mutual_expr(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Mutual)?;
        let origin = self.fresh_origin();
        self.expect(&TokenKind::LBrace)?;
        if self.at(&TokenKind::RBrace) {
            return Err(Trap::error(
                "`mutual` group must contain at least one entry",
                Some(start.merge(self.peek().span)),
            ));
        }
        let mut entries = Vec::new();
        let mut seen = std::collections::HashSet::new();
        loop {
            let (name, name_sp) = self.expect_ident()?;
            if !seen.insert(name.clone()) {
                return Err(Trap::error(
                    format!("duplicate entry `{name}` in `mutual` group"),
                    Some(name_sp),
                ));
            }
            let constraint = if self.eat(&TokenKind::Colon) {
                Some(self.parse_expression()?)
            } else {
                None
            };
            self.expect(&TokenKind::Eq)?;
            let value = self.parse_expression()?;
            let entry_span = name_sp.merge(value.span);
            entries.push(crate::syntax::ast::MutualEntry {
                span: entry_span,
                name,
                constraint,
                value,
            });
            if self.eat(&TokenKind::Comma) {
                if self.at(&TokenKind::RBrace) {
                    break;
                }
            } else {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace)?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::Mutual(Box::new(crate::syntax::ast::MutualDef {
                origin,
                entries,
                free_vars: Vec::new(),
            })),
        })
    }

    fn parse_trait_def(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Trait)?;
        self.expect(&TokenKind::LParen)?;
        let (self_param, _) = self.expect_ident()?;
        self.expect(&TokenKind::RParen)?;
        let trait_origin = self.fresh_origin();
        let factory_origin = self.fresh_origin();
        let struct_origin = self.fresh_origin();
        let (slots, predicate, end) = self.parse_struct_body()?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::TraitDef(Box::new(TraitDef {
                trait_origin,
                factory_origin,
                struct_origin,
                self_param,
                slots,
                predicate,
                free_vars: Vec::new(),
            })),
        })
    }

    fn starts_record_entry(&self) -> bool {
        if Self::is_argument_label(self.peek_kind()) && self.peek_n(1).kind == TokenKind::Eq {
            return true;
        }
        if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
            return false;
        }
        if self.peek_n(1).kind != TokenKind::LParen {
            return false;
        }
        let mut depth = 0;
        for (offset, token) in self.tokens[self.pos + 1..].iter().enumerate() {
            match token.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return matches!(
                            self.peek_n(offset + 2).kind,
                            TokenKind::Colon
                                | TokenKind::FatArrow
                                | TokenKind::LBrace
                                | TokenKind::If
                                | TokenKind::While
                                | TokenKind::For
                                | TokenKind::Match
                                | TokenKind::Do
                        );
                    }
                }

                _ => {}
            }
        }
        false
    }

    pub(super) fn parse_record_entry(&mut self) -> Result<FieldAssign, Trap> {
        let (name, name_sp) = if self.peek_n(1).kind == TokenKind::Eq {
            self.expect_argument_label()?
        } else {
            self.expect_ident()?
        };
        let value = if self.at(&TokenKind::LParen) {
            let (params, param_predicate, params_sp) = self.parse_parameter_list()?;
            let result_constraint = self.parse_opt_result_constraint()?;
            let origin = self.fresh_origin();
            let body = if self.eat(&TokenKind::FatArrow) {
                self.parse_statement()?.into_stmt()
            } else {
                self.parse_control_body()?.into_stmt()
            };
            let fn_span = params_sp.merge(body.span);
            Expr {
                span: fn_span,
                kind: ExprKind::Lambda {
                    origin,
                    params,
                    param_predicate,
                    result_constraint,
                    body: Box::new(body),
                    free_vars: Vec::new(),
                },
            }
        } else {
            self.expect(&TokenKind::Eq)?;
            self.parse_expression()?
        };
        let span = name_sp.merge(value.span);
        Ok(FieldAssign { span, name, value })
    }

    fn parse_enum_def(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Enum)?;
        let origin = self.fresh_origin();
        self.expect(&TokenKind::LBrace)?;
        let mut symbols = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            let (sym, _) = self.expect_ident()?;
            symbols.push(sym);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace)?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::EnumDef { origin, symbols },
        })
    }

    fn parse_tuple_items(&mut self) -> Result<(Vec<Expr>, Span), Trap> {
        self.expect(&TokenKind::LBracket)?;
        let mut items = Vec::new();
        while !self.at(&TokenKind::RBracket) {
            items.push(self.parse_expression()?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBracket)?;
        Ok((items, end))
    }

    fn parse_tuple_lit(&mut self) -> Result<Expr, Trap> {
        let start = self.peek().span;
        let (items, end) = self.parse_tuple_items()?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::TupleLit(items),
        })
    }

    fn parse_tuple_shape_items(&mut self) -> Result<(Vec<Expr>, Span), Trap> {
        self.expect(&TokenKind::LBracket)?;
        let mut items = Vec::new();
        while !self.at(&TokenKind::RBracket) {
            items.push(self.parse_tuple_shape_item()?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBracket)?;
        Ok((items, end))
    }

    fn parse_tuple_shape_item(&mut self) -> Result<Expr, Trap> {
        if self.at(&TokenKind::LBrace)
            && matches!(self.peek_n(1).kind, TokenKind::Ident(_))
            && self.peek_n(2).kind == TokenKind::Colon
        {
            let saved_pos = self.pos;
            let start = self.expect(&TokenKind::LBrace)?;
            let (first_name, first_sp) = self.expect_ident()?;
            self.expect(&TokenKind::Colon)?;
            let first_constraint = self.parse_expression()?;
            if self.at(&TokenKind::Pipe) {
                // `{ x: C | pred }` is a predicate set (possibly followed by operators).
                self.pos = saved_pos;
                return self.parse_expression();
            }
            let mut fields = vec![ShapeField {
                span: first_sp.merge(first_constraint.span),
                name: first_name,
                constraint: first_constraint,
            }];
            if self.eat(&TokenKind::Comma) {
                while !self.at(&TokenKind::RBrace) {
                    let (name, name_sp) = self.expect_ident()?;
                    self.expect(&TokenKind::Colon)?;
                    let constraint = self.parse_expression()?;
                    fields.push(ShapeField {
                        span: name_sp.merge(constraint.span),
                        name,
                        constraint,
                    });
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
            }
            let end = self.expect(&TokenKind::RBrace)?;
            return Ok(Expr {
                span: start.merge(end),
                kind: ExprKind::ShapeExpr {
                    fields,
                    predicate: None,
                },
            });
        }
        self.parse_expression()
    }

    fn parse_shape_expr(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Has)?;
        if self.at(&TokenKind::LBracket) {
            let (items, end) = self.parse_tuple_shape_items()?;
            return Ok(Expr {
                span: start.merge(end),
                kind: ExprKind::TupleShapeExpr(items),
            });
        }
        self.expect(&TokenKind::LBrace)?;
        let mut fields = Vec::new();
        let mut predicate = None;

        while !self.at(&TokenKind::RBrace) {
            if self.at(&TokenKind::Pipe) {
                predicate = Some(self.parse_predicate_clause()?);
                break;
            }
            let (name, name_sp) = self.expect_ident()?;
            self.expect(&TokenKind::Colon)?;
            let constraint = self.parse_expression()?;
            fields.push(ShapeField {
                span: name_sp.merge(constraint.span),
                name,
                constraint,
            });
            if self.eat(&TokenKind::Comma) {
                if self.at(&TokenKind::Pipe) {
                    predicate = Some(self.parse_predicate_clause()?);
                    break;
                }
            } else if self.at(&TokenKind::Pipe) {
                predicate = Some(self.parse_predicate_clause()?);
                break;
            } else {
                break;
            }
        }

        let end = self.expect(&TokenKind::RBrace)?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::ShapeExpr { fields, predicate },
        })
    }
}

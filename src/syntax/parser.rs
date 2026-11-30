use crate::diag::{Span, Trap};
use crate::syntax::ast::*;
use crate::syntax::free_vars::resolve_free_vars;
use crate::syntax::token::{Token, TokenKind};

/// Parses a token stream into an AST [`Module`] with unique [`OriginId`]s and resolved free variables.
pub fn parse(module_id: ModuleId, tokens: &[Token]) -> Result<Module, Trap> {
    let mut parser = Parser {
        module_id,
        tokens,
        pos: 0,
        next_origin: 0,
    };
    let mut module = parser.parse_module()?;
    resolve_free_vars(&mut module);
    Ok(module)
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
enum ParsedStmt {
    Expr(Expr),
    Action { stmt: Stmt, brace_ended: bool },
}

impl ParsedStmt {
    fn into_stmt(self) -> Stmt {
        match self {
            ParsedStmt::Expr(expr) => Stmt {
                span: expr.span,
                kind: StmtKind::Expr(expr),
            },
            ParsedStmt::Action { stmt, .. } => stmt,
        }
    }

    fn is_brace_ended_action(&self) -> bool {
        matches!(
            self,
            ParsedStmt::Action {
                brace_ended: true,
                ..
            }
        )
    }

    fn span(&self) -> Span {
        match self {
            ParsedStmt::Expr(expr) => expr.span,
            ParsedStmt::Action { stmt, .. } => stmt.span,
        }
    }
}

struct Parser<'a> {
    module_id: ModuleId,
    tokens: &'a [Token],
    pos: usize,
    next_origin: u32,
}

impl<'a> Parser<'a> {
    fn fresh_origin(&mut self) -> OriginId {
        let node = self.next_origin;
        self.next_origin += 1;
        OriginId::Ast {
            module: self.module_id,
            node,
        }
    }

    fn peek(&self) -> &Token {
        self.peek_n(0)
    }

    fn peek_n(&self, n: usize) -> &Token {
        let idx = (self.pos + n).min(self.tokens.len().saturating_sub(1));
        &self.tokens[idx]
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn at(&self, kind: &TokenKind) -> bool {
        self.peek_kind() == kind
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Eof)
    }

    fn bump(&mut self) -> &Token {
        let tok = &self.tokens[self.pos.min(self.tokens.len() - 1)];
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind) -> Result<Span, Trap> {
        if self.at(kind) {
            Ok(self.bump().span)
        } else {
            Err(Trap::error(
                format!(
                    "expected {}, found {}",
                    kind.description(),
                    self.peek_kind().description()
                ),
                Some(self.peek().span),
            ))
        }
    }

    fn expect_ident(&mut self) -> Result<(String, Span), Trap> {
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                let sp = self.bump().span;
                Ok((name, sp))
            }
            other => Err(Trap::error(
                format!("expected identifier, found {}", other.description()),
                Some(self.peek().span),
            )),
        }
    }

    fn parse_module(&mut self) -> Result<Module, Trap> {
        let mut entries = Vec::new();
        while !self.at_eof() {
            let parsed = if self.at(&TokenKind::Let) {
                self.parse_let(true)?
            } else {
                self.parse_statement()?
            };
            match parsed {
                ParsedStmt::Action {
                    stmt,
                    brace_ended: true,
                } => {
                    // Brace-ended action statement; optional trailing semicolon is NOT part of BNF
                    // `<entry> ::= <statement> ";" | <brace-ended-statement>`, though `<statement> ";"`
                    // also accepts `<brace-ended-statement> ";"`.
                    let _ = self.eat(&TokenKind::Semi);
                    entries.push(stmt);
                }
                other => {
                    self.expect(&TokenKind::Semi)?;
                    entries.push(other.into_stmt());
                }
            }
        }
        Ok(Module {
            id: self.module_id,
            entries,
        })
    }

    fn parse_statement(&mut self) -> Result<ParsedStmt, Trap> {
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

    fn parse_control_body(&mut self) -> Result<ParsedStmt, Trap> {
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

    fn parse_let(&mut self, top_level: bool) -> Result<ParsedStmt, Trap> {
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

    fn parse_while(&mut self) -> Result<ParsedStmt, Trap> {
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

    fn parse_for(&mut self) -> Result<ParsedStmt, Trap> {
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

    fn parse_do(&mut self) -> Result<ParsedStmt, Trap> {
        let start = self.expect(&TokenKind::Do)?;
        let label = self.parse_opt_label();
        let constraint = if self.eat(&TokenKind::Colon) {
            Some(Box::new(self.parse_or()?))
        } else {
            None
        };
        self.parse_braced_block(Some(start), label, constraint)
    }

    fn parse_braced_block(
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

    fn parse_if(&mut self) -> Result<ParsedStmt, Trap> {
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

    fn parse_match(&mut self) -> Result<ParsedStmt, Trap> {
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
            let raw_selector = self.parse_or()?;
            let selector = if self.eat(&TokenKind::FatArrow) {
                raw_selector
            } else if self.eat(&TokenKind::ThinArrow) {
                Expr {
                    span: raw_selector.span,
                    kind: ExprKind::EnumeratedSet(vec![raw_selector]),
                }
            } else {
                let tok = self.peek();
                return Err(Trap::error(
                    format!("expected `=>` or `->`, found {}", tok.kind.description()),
                    Some(tok.span),
                ));
            };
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

    // ---- Expressions (Pratt / precedence climbing) ----

    fn continue_expr_from_primary(&mut self, primary: Expr) -> Result<Expr, Trap> {
        let lhs = self.parse_postfix_from(primary)?;
        let lhs = self.parse_product_from(lhs)?;
        let lhs = self.parse_sum_from(lhs)?;
        let lhs = self.parse_range_from(lhs)?;
        let lhs = self.parse_intersection_from(lhs)?;
        let lhs = self.parse_union_from(lhs)?;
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

    fn is_signature_start(&self) -> bool {
        self.peek_n(0).kind == TokenKind::Fn
            && self.peek_n(1).kind == TokenKind::LParen
            && self.peek_n(2).kind == TokenKind::LParen
    }

    fn parse_expression(&mut self) -> Result<Expr, Trap> {
        match self.peek_kind() {
            TokenKind::Fn if !self.is_signature_start() => self.parse_lambda_expr_in_expr_pos(),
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

    fn parse_or(&mut self) -> Result<Expr, Trap> {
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
        let lhs = self.parse_union()?;
        self.parse_pipe_from(lhs)
    }

    fn parse_pipe_from(&mut self, mut lhs: Expr) -> Result<Expr, Trap> {
        while self.eat(&TokenKind::PipeGt) {
            let rhs = self.parse_union()?;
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
            TokenKind::LParen => {
                let start = self.expect(&TokenKind::LParen)?;
                let inner = self.parse_expression()?;
                let end = self.expect(&TokenKind::RParen)?;
                Ok(Expr {
                    span: start.merge(end),
                    kind: inner.kind,
                })
            }
            TokenKind::Fn if self.is_signature_start() => self.parse_signature_expr(),
            TokenKind::Fn => self.parse_control_lambda_literal(),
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

    fn parse_parameter_list(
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

    fn parse_opt_result_constraint(&mut self) -> Result<Option<Box<ResultClause>>, Trap> {
        if self.eat(&TokenKind::Colon) {
            let origin = self.fresh_origin();
            Ok(Some(Box::new(ResultClause::new(origin, self.parse_or()?))))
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

    fn parse_signature_expr(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Fn)?;
        self.expect(&TokenKind::LParen)?;
        self.expect(&TokenKind::LParen)?;
        let mut params: Vec<SignatureParam> = Vec::new();
        let mut param_predicate: Option<PredicateClause> = None;

        if !self.at(&TokenKind::RParen) {
            loop {
                if self.at(&TokenKind::Pipe) {
                    return Err(Trap::error(
                        "signature predicate requires at least one parameter",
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
                if self.at(&TokenKind::Eq) {
                    return Err(Trap::error(
                        "signature parameters cannot have default values",
                        Some(self.peek().span),
                    ));
                }
                let start_sp = pos_sp.unwrap_or(name_sp);
                let end_sp = constraint.as_ref().map(|e| e.span).unwrap_or(name_sp);
                params.push(SignatureParam {
                    span: start_sp.merge(end_sp),
                    is_pos: pos_sp.is_some(),
                    name,
                    constraint,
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

        self.expect(&TokenKind::RParen)?;
        let result = if self.eat(&TokenKind::ThinArrow) {
            let origin = self.fresh_origin();
            Some(Box::new(ResultClause::new(
                origin,
                self.parse_expression()?,
            )))
        } else {
            None
        };
        let end = self.expect(&TokenKind::RParen)?;
        Ok(Expr {
            span: start.merge(end),
            kind: ExprKind::Signature {
                params,
                param_predicate,
                result,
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

    fn parse_record_entry(&mut self) -> Result<FieldAssign, Trap> {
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

    fn parse_shape_expr(&mut self) -> Result<Expr, Trap> {
        let start = self.expect(&TokenKind::Has)?;
        if self.at(&TokenKind::LBracket) {
            let (items, end) = self.parse_tuple_items()?;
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

fn stmt_into_value_expr(stmt: Stmt) -> Result<Expr, Span> {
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
        | ExprKind::Lambda { .. }
        | ExprKind::Signature { .. } => false,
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

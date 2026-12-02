mod expr;
mod stmt;

use stmt::stmt_into_value_expr;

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
        in_result_constraint: false,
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
    in_result_constraint: bool,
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
}

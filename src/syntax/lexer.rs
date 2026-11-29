use unicode_ident::{is_xid_continue, is_xid_start};

use crate::diag::{FileId, Span, Trap};
use crate::syntax::token::{Token, TokenKind};

/// Lexes a UTF-8 Chirp source string into a token stream ending with `TokenKind::Eof`.
pub fn lex(file: FileId, src: &str) -> Result<Vec<Token>, Trap> {
    let mut lexer = Lexer { file, src, pos: 0 };
    lexer.lex_all()
}

struct Lexer<'a> {
    file: FileId,
    src: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn peek_char(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.rest().starts_with(pat)
    }

    fn span(&self, start: usize, end: usize) -> Span {
        Span::new(self.file, start, end)
    }

    fn lex_all(&mut self) -> Result<Vec<Token>, Trap> {
        let mut tokens = Vec::new();
        loop {
            self.skip_whitespace_and_comments();
            let start = self.pos;
            let Some(ch) = self.peek_char() else {
                tokens.push(Token::new(TokenKind::Eof, self.span(start, start)));
                return Ok(tokens);
            };

            let kind = match ch {
                '(' => {
                    self.pos += 1;
                    TokenKind::LParen
                }
                ')' => {
                    self.pos += 1;
                    TokenKind::RParen
                }
                '[' => {
                    self.pos += 1;
                    TokenKind::LBracket
                }
                ']' => {
                    self.pos += 1;
                    TokenKind::RBracket
                }
                '{' => {
                    self.pos += 1;
                    TokenKind::LBrace
                }
                '}' => {
                    self.pos += 1;
                    TokenKind::RBrace
                }
                ',' => {
                    self.pos += 1;
                    TokenKind::Comma
                }
                ';' => {
                    self.pos += 1;
                    TokenKind::Semi
                }
                ':' => {
                    self.pos += 1;
                    TokenKind::Colon
                }
                '@' => {
                    self.pos += 1;
                    TokenKind::At
                }
                '|' => {
                    if self.starts_with("||") {
                        self.pos += 2;
                        TokenKind::OrOr
                    } else if self.starts_with("|>") {
                        self.pos += 2;
                        TokenKind::PipeGt
                    } else {
                        self.pos += 1;
                        TokenKind::Pipe
                    }
                }
                '+' => {
                    if self.starts_with("+=") {
                        self.pos += 2;
                        TokenKind::PlusEq
                    } else {
                        self.pos += 1;
                        TokenKind::Plus
                    }
                }
                '*' => {
                    if self.starts_with("*=") {
                        self.pos += 2;
                        TokenKind::StarEq
                    } else {
                        self.pos += 1;
                        TokenKind::Star
                    }
                }
                '/' => {
                    if self.starts_with("/=") {
                        self.pos += 2;
                        TokenKind::SlashEq
                    } else {
                        self.pos += 1;
                        TokenKind::Slash
                    }
                }
                '%' => {
                    if self.starts_with("%=") {
                        self.pos += 2;
                        TokenKind::PercentEq
                    } else {
                        self.pos += 1;
                        TokenKind::Percent
                    }
                }
                '~' => {
                    self.pos += 1;
                    TokenKind::Tilde
                }
                '\\' => {
                    self.pos += 1;
                    TokenKind::Backslash
                }
                '.' => {
                    if self.starts_with("...") {
                        self.pos += 3;
                        TokenKind::DotDotDot
                    } else if self.starts_with("..=") {
                        self.pos += 3;
                        TokenKind::DotDotEq
                    } else if self.starts_with("..") {
                        self.pos += 2;
                        TokenKind::DotDot
                    } else {
                        self.pos += 1;
                        TokenKind::Dot
                    }
                }
                '=' => {
                    if self.starts_with("=>") {
                        self.pos += 2;
                        TokenKind::FatArrow
                    } else if self.starts_with("==") {
                        self.pos += 2;
                        TokenKind::EqEq
                    } else {
                        self.pos += 1;
                        TokenKind::Eq
                    }
                }
                '-' => {
                    if self.starts_with("->") {
                        self.pos += 2;
                        TokenKind::ThinArrow
                    } else if self.starts_with("-=") {
                        self.pos += 2;
                        TokenKind::MinusEq
                    } else {
                        self.pos += 1;
                        TokenKind::Minus
                    }
                }
                '!' => {
                    if self.starts_with("!=") {
                        self.pos += 2;
                        TokenKind::BangEq
                    } else {
                        self.pos += 1;
                        TokenKind::Bang
                    }
                }
                '<' => {
                    if self.starts_with("<=") {
                        self.pos += 2;
                        TokenKind::Le
                    } else {
                        self.pos += 1;
                        TokenKind::Lt
                    }
                }
                '>' => {
                    if self.starts_with(">=") {
                        self.pos += 2;
                        TokenKind::Ge
                    } else {
                        self.pos += 1;
                        TokenKind::Gt
                    }
                }
                '&' => {
                    if self.starts_with("&&") {
                        self.pos += 2;
                        TokenKind::AndAnd
                    } else {
                        return Err(Trap::error(
                            "unexpected `&`; boolean conjunction is `&&`",
                            Some(self.span(start, start + 1)),
                        ));
                    }
                }
                '≤' => {
                    self.pos += ch.len_utf8();
                    TokenKind::Le
                }
                '≥' => {
                    self.pos += ch.len_utf8();
                    TokenKind::Ge
                }
                '∈' => {
                    self.pos += ch.len_utf8();
                    TokenKind::In
                }
                '∉' => {
                    self.pos += ch.len_utf8();
                    TokenKind::NotIn
                }
                '⊆' => {
                    self.pos += ch.len_utf8();
                    TokenKind::SubsetEq
                }
                '⊂' => {
                    self.pos += ch.len_utf8();
                    TokenKind::Subset
                }
                '∪' => {
                    self.pos += ch.len_utf8();
                    TokenKind::Union
                }
                '∩' => {
                    self.pos += ch.len_utf8();
                    TokenKind::Intersect
                }
                '\'' => self.lex_char(start)?,
                '"' => self.lex_string(start)?,
                '#' => self.lex_label(start)?,
                c if c.is_ascii_digit() => self.lex_integer(start),
                '_' => self.lex_word(start, true)?,
                c if is_xid_start(c) => self.lex_word(start, false)?,
                other => {
                    self.pos += other.len_utf8();
                    return Err(Trap::error(
                        format!("unexpected character `{other}`"),
                        Some(self.span(start, self.pos)),
                    ));
                }
            };

            tokens.push(Token::new(kind, self.span(start, self.pos)));
        }
    }

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            let mut progressed = false;
            while let Some(c) = self.peek_char() {
                if matches!(c, ' ' | '\t' | '\n' | '\r') {
                    self.pos += c.len_utf8();
                    progressed = true;
                } else {
                    break;
                }
            }
            if self.starts_with("//") {
                self.pos += 2;
                while let Some(c) = self.bump_char() {
                    if c == '\n' {
                        break;
                    }
                }
                progressed = true;
            }
            if !progressed {
                break;
            }
        }
    }

    fn lex_integer(&mut self, start: usize) -> TokenKind {
        while let Some(c) = self.peek_char() {
            if c.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        TokenKind::Integer(self.src[start..self.pos].to_string())
    }

    fn lex_label(&mut self, start: usize) -> Result<TokenKind, Trap> {
        self.pos += 1; // '#'
        let name_start = self.pos;
        if self.peek_char() == Some('_') {
            self.pos += 1;
            let Some(next) = self.peek_char() else {
                return Err(Trap::error(
                    "label starting with `#_` must be followed by a letter or Unicode XID_Start character",
                    Some(self.span(start, self.pos)),
                ));
            };
            if !is_xid_start(next) {
                return Err(Trap::error(
                    format!("invalid character `{next}` after `#_` in label"),
                    Some(self.span(start, self.pos + next.len_utf8())),
                ));
            }
        } else {
            let Some(first) = self.peek_char() else {
                return Err(Trap::error(
                    "expected label name after `#`",
                    Some(self.span(start, self.pos)),
                ));
            };
            if !is_xid_start(first) {
                return Err(Trap::error(
                    format!("invalid character `{first}` after `#` in label"),
                    Some(self.span(start, self.pos + first.len_utf8())),
                ));
            }
        }

        let first = self.bump_char().expect("XID_Start expected");
        debug_assert!(is_xid_start(first));
        while let Some(c) = self.peek_char() {
            if is_xid_continue(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        Ok(TokenKind::Label(self.src[name_start..self.pos].to_string()))
    }

    fn lex_word(&mut self, start: usize, leading_underscore: bool) -> Result<TokenKind, Trap> {
        if leading_underscore {
            self.pos += 1;
            let Some(next) = self.peek_char() else {
                return Err(Trap::error(
                    "identifier starting with `_` must be followed by a letter or Unicode XID_Start character",
                    Some(self.span(start, self.pos)),
                ));
            };
            if !is_xid_start(next) {
                return Err(Trap::error(
                    format!("invalid character `{next}` after leading `_` in identifier"),
                    Some(self.span(start, self.pos + next.len_utf8())),
                ));
            }
        }

        // Consume XID_Start (guaranteed above if leading_underscore, or by caller otherwise)
        let first = self.bump_char().expect("XID_Start expected");
        debug_assert!(is_xid_start(first));

        while let Some(c) = self.peek_char() {
            if is_xid_continue(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }

        let word = &self.src[start..self.pos];
        let kind = match word {
            "let" => TokenKind::Let,
            "pub" => TokenKind::Pub,
            "mut" => TokenKind::Mut,
            "final" => TokenKind::Final,
            "struct" => TokenKind::Struct,
            "enum" => TokenKind::Enum,
            "has" => TokenKind::Has,
            "trait" => TokenKind::Trait,
            "impl" => TokenKind::Impl,
            "fn" => TokenKind::Fn,
            "mutual" => TokenKind::Mutual,
            "do" => TokenKind::Do,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "match" => TokenKind::Match,
            "for" => TokenKind::For,
            "while" => TokenKind::While,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "return" => TokenKind::Return,
            "_in" => TokenKind::In,
            "_notin" => TokenKind::NotIn,
            "_union" => TokenKind::Union,
            "_inter" => TokenKind::Intersect,
            "_subseteq" => TokenKind::SubsetEq,
            "_subset" => TokenKind::Subset,
            _ => TokenKind::Ident(word.to_string()),
        };
        Ok(kind)
    }

    fn lex_char(&mut self, start: usize) -> Result<TokenKind, Trap> {
        self.pos += 1; // opening '\''
        let ch = match self.peek_char() {
            None | Some('\n') | Some('\r') => {
                return Err(Trap::error(
                    "unterminated character literal",
                    Some(self.span(start, self.pos)),
                ));
            }
            Some('\'') => {
                self.pos += 1;
                return Err(Trap::error(
                    "empty character literal",
                    Some(self.span(start, self.pos)),
                ));
            }
            Some('\\') => self.lex_escape(start)?,
            Some(c) => {
                self.pos += c.len_utf8();
                c
            }
        };

        if self.peek_char() != Some('\'') {
            return Err(Trap::error(
                "unterminated or multi-character literal",
                Some(self.span(start, self.pos)),
            ));
        }
        self.pos += 1; // closing '\''
        Ok(TokenKind::Char(ch))
    }

    fn lex_string(&mut self, start: usize) -> Result<TokenKind, Trap> {
        self.pos += 1; // opening '"'
        let mut out = String::new();
        loop {
            match self.peek_char() {
                None | Some('\n') | Some('\r') => {
                    return Err(Trap::error(
                        "unterminated string literal",
                        Some(self.span(start, self.pos)),
                    ));
                }
                Some('"') => {
                    self.pos += 1;
                    return Ok(TokenKind::String(out));
                }
                Some('\\') => {
                    out.push(self.lex_escape(start)?);
                }
                Some(c) => {
                    self.pos += c.len_utf8();
                    out.push(c);
                }
            }
        }
    }

    fn lex_escape(&mut self, lit_start: usize) -> Result<char, Trap> {
        let esc_start = self.pos;
        self.pos += 1; // '\\'
        let Some(code) = self.bump_char() else {
            return Err(Trap::error(
                "unterminated escape sequence",
                Some(self.span(lit_start, self.pos)),
            ));
        };
        match code {
            'n' => Ok('\n'),
            'r' => Ok('\r'),
            't' => Ok('\t'),
            '\\' => Ok('\\'),
            '\'' => Ok('\''),
            '"' => Ok('"'),
            '0' => Ok('\0'),
            'u' => {
                if self.bump_char() != Some('{') {
                    return Err(Trap::error(
                        "expected `{` in `\\u{...}` escape",
                        Some(self.span(esc_start, self.pos)),
                    ));
                }
                let hex_start = self.pos;
                while let Some(c) = self.peek_char() {
                    if c == '}' {
                        break;
                    }
                    if c.is_ascii_hexdigit() {
                        self.pos += 1;
                    } else {
                        return Err(Trap::error(
                            "invalid hex digit in `\\u{...}` escape",
                            Some(self.span(esc_start, self.pos + c.len_utf8())),
                        ));
                    }
                }
                let hex = &self.src[hex_start..self.pos];
                if self.bump_char() != Some('}') || hex.is_empty() || hex.len() > 6 {
                    return Err(Trap::error(
                        "invalid `\\u{...}` Unicode escape",
                        Some(self.span(esc_start, self.pos)),
                    ));
                }
                let val = u32::from_str_radix(hex, 16).map_err(|_| {
                    Trap::error(
                        "invalid hexadecimal code point",
                        Some(self.span(esc_start, self.pos)),
                    )
                })?;
                char::from_u32(val).ok_or_else(|| {
                    Trap::error(
                        format!("code point U+{val:X} is not a valid Unicode scalar value"),
                        Some(self.span(esc_start, self.pos)),
                    )
                })
            }
            other => Err(Trap::error(
                format!("unknown escape sequence `\\{other}`"),
                Some(self.span(esc_start, self.pos)),
            )),
        }
    }
}

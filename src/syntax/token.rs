use std::fmt;

use crate::diag::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    // Keywords
    Let,
    Pub,
    Mut,
    Final,
    Struct,
    Enum,
    Has,
    Trait,
    Impl,
    Fn,
    Mutual,
    Do,
    If,
    Else,
    Match,
    For,
    While,
    Break,
    Continue,
    Return,

    // Literals & identifiers
    Ident(String),
    Label(String),
    Integer(String),
    Char(char),
    String(String),

    // Delimiters & punctuation
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Dot,
    Comma,
    Semi,
    Colon,
    Eq,
    Pipe,
    PipeGt,    // |>
    At,        // @
    FatArrow,  // =>
    ThinArrow, // ->

    // Arithmetic & boolean operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,    // +=
    MinusEq,   // -=
    StarEq,    // *=
    SlashEq,   // /=
    PercentEq, // %=
    Bang,
    AndAnd, // &&
    OrOr,   // ||

    // Comparisons & set operators
    EqEq,      // ==
    BangEq,    // !=
    Lt,        // <
    Le,        // <= or ≤
    Gt,        // >
    Ge,        // >= or ≥
    In,        // ∈ or _in
    NotIn,     // ∉ or _notin
    SubsetEq,  // ⊆
    Subset,    // ⊂
    Tilde,     // ~
    Union,     // ∪
    Intersect, // ∩
    Backslash, // \
    DotDot,    // ..
    DotDotEq,  // ..=
    DotDotDot, // ...

    Eof,
}

impl TokenKind {
    pub fn description(&self) -> &'static str {
        match self {
            TokenKind::Let => "`let`",
            TokenKind::Pub => "`pub`",
            TokenKind::Mut => "`mut`",
            TokenKind::Final => "`final`",
            TokenKind::Struct => "`struct`",
            TokenKind::Enum => "`enum`",
            TokenKind::Has => "`has`",
            TokenKind::Trait => "`trait`",
            TokenKind::Impl => "`impl`",
            TokenKind::Fn => "`fn`",
            TokenKind::Mutual => "`mutual`",
            TokenKind::Do => "`do`",
            TokenKind::If => "`if`",
            TokenKind::Else => "`else`",
            TokenKind::Match => "`match`",
            TokenKind::For => "`for`",
            TokenKind::While => "`while`",
            TokenKind::Break => "`break`",
            TokenKind::Continue => "`continue`",
            TokenKind::Return => "`return`",
            TokenKind::Ident(_) => "identifier",
            TokenKind::Label(_) => "label",
            TokenKind::Integer(_) => "integer literal",
            TokenKind::Char(_) => "character literal",
            TokenKind::String(_) => "string literal",
            TokenKind::LParen => "`(`",
            TokenKind::RParen => "`)`",
            TokenKind::LBracket => "`[`",
            TokenKind::RBracket => "`]`",
            TokenKind::LBrace => "`{`",
            TokenKind::RBrace => "`}`",
            TokenKind::Dot => "`.`",
            TokenKind::Comma => "`,`",
            TokenKind::Semi => "`;`",
            TokenKind::Colon => "`:`",
            TokenKind::Eq => "`=`",
            TokenKind::Pipe => "`|`",
            TokenKind::PipeGt => "`|>`",
            TokenKind::At => "`@`",
            TokenKind::FatArrow => "`=>`",
            TokenKind::ThinArrow => "`->`",
            TokenKind::Plus => "`+`",
            TokenKind::Minus => "`-`",
            TokenKind::Star => "`*`",
            TokenKind::Slash => "`/`",
            TokenKind::Percent => "`%`",
            TokenKind::PlusEq => "`+=`",
            TokenKind::MinusEq => "`-=`",
            TokenKind::StarEq => "`*=`",
            TokenKind::SlashEq => "`/=`",
            TokenKind::PercentEq => "`%=`",
            TokenKind::Bang => "`!`",
            TokenKind::AndAnd => "`&&`",
            TokenKind::OrOr => "`||`",
            TokenKind::EqEq => "`==`",
            TokenKind::BangEq => "`!=`",
            TokenKind::Lt => "`<`",
            TokenKind::Le => "`<=`",
            TokenKind::Gt => "`>`",
            TokenKind::Ge => "`>=`",
            TokenKind::In => "`∈`",
            TokenKind::NotIn => "`∉`",
            TokenKind::SubsetEq => "`⊆`",
            TokenKind::Subset => "`⊂`",
            TokenKind::Tilde => "`~`",
            TokenKind::Union => "`∪`",
            TokenKind::Intersect => "`∩`",
            TokenKind::Backslash => "`\\`",
            TokenKind::DotDot => "`..`",
            TokenKind::DotDotEq => "`..=`",
            TokenKind::DotDotDot => "`...`",
            TokenKind::Eof => "end of file",
        }
    }
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKind::Ident(s) => write!(f, "Ident({s:?})"),
            TokenKind::Integer(s) => write!(f, "Integer({s})"),
            TokenKind::Char(c) => write!(f, "Char({c:?})"),
            TokenKind::String(s) => write!(f, "String({s:?})"),
            other => write!(f, "{other:?}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }
}

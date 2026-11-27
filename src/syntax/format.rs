use crate::diag::{FileId, Trap};
use crate::syntax::lexer::lex;
use crate::syntax::token::TokenKind;

fn canonical_transient_operator(raw: &str) -> Option<&'static str> {
    match raw {
        "_in" => Some("∈"),
        "_notin" => Some("∉"),
        "_union" => Some("∪"),
        "_inter" => Some("∩"),
        "_subseteq" => Some("⊆"),
        "_subset" => Some("⊂"),
        _ => None,
    }
}

/// Canonicalizes transient `_`-prefixed ASCII operator tokens into their Unicode symbols
/// while preserving all comments, literals, and whitespace byte-for-byte.
pub fn format_text(file: FileId, src: &str) -> Result<String, Trap> {
    let tokens = lex(file, src)?;
    let mut out = String::with_capacity(src.len());
    let mut prev_end = 0;

    for tok in &tokens {
        let start = tok.span.start;
        let end = tok.span.end;
        out.push_str(&src[prev_end..start]);
        if tok.kind == TokenKind::Eof {
            prev_end = end;
            break;
        }
        let raw = &src[start..end];
        if let Some(canon) = canonical_transient_operator(raw) {
            out.push_str(canon);
        } else {
            out.push_str(raw);
        }
        prev_end = end;
    }

    out.push_str(&src[prev_end..]);
    Ok(out)
}

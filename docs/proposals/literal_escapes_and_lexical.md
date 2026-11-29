STATUS: Draft

# Proposal: Character and String Literal Escapes and Lexical Completion

> [!Note]
> This draft proposes a minimal v0.1 escape subset for `CHAR` and `STRING` literals to unblock real Chirp code, while keeping broader lexical decisions (multiline/raw strings, numeric bases, and Unicode normalization) open.

## Problem

[Appendix A. Lexical structure](../spec/appendix_a_lexical.md#literal-tokens) currently restricts `CHAR` and `STRING` literals to single-line unescaped characters excluding the delimiter and backslash, leaving escape sequences and remaining lexical details in [Open lexical decisions](../spec/appendix_a_lexical.md#open-lexical-decisions).

In practice, realistic Chirp programs—including [examples/with_proposals/lexer.chirp](../../examples/with_proposals/lexer.chirp)—already rely on escaped characters such as `'\n'`, `'\r'`, `'\t'`, `'\\'`, `'\''`, `'\"'`, and `\u{...}`.

## Goals

- Specify standard character and string escape sequences in [appendix_a_lexical.md](../spec/appendix_a_lexical.md) so code handling whitespace, delimiters, quotes, and arbitrary Unicode scalar *values* can be written without awkward workarounds.
- Resolve the remaining lexical specifications needed for stable Dynamic Chirp source files.

## Proposed v0.1 direction (escapes)

- **Simple escapes:** Support `\n` (U+000A), `\r` (U+000D), `\t` (U+0009), `\\` (U+005C), `\'` (U+0027), `\"` (U+0022), and `\0` (U+0000) inside both `CHAR` and `STRING` literals.
- **Unicode scalar escapes:** Support `\u{H...}` with 1–6 ASCII hexadecimal digits denoting a valid Unicode scalar *value* (`0x0..=0xD7FF` or `0xE000..=0x10FFFF`); surrogates, out-of-range values, empty braces, or unknown escape sequences are lexical **errors**.
- **No byte escapes:** Omit `\x..` byte escapes because `char` and `string` operate on Unicode scalar *values*, not raw bytes.

## Open questions

- **Multiline and raw strings:** Should `STRING` literals allow unescaped newlines, or should multiline / raw string literals have separate delimiter syntax?
- **Numeric literal formats:** Should `INTEGER` literals support hexadecimal (`0x...`), binary (`0b...`), octal (`0o...`), and `_` digit separators?
- **Unicode and whitespace rules:** Which Unicode version defines `XID_Start` / `XID_Continue`, whether identifiers are NFC-normalized or compared by raw code points, and which exact whitespace/newline code points separate tokens?

## Dependencies

- **Upstream:** None.
- **Downstream:** None.

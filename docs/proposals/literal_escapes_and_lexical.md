STATUS: Draft

# Proposal: Character and String Literal Escapes and Lexical Completion

> [!Note]
> This is a placeholder proposal recording an open specification gap. The exact lexical rules remain open.

## Problem

[Appendix A. Lexical structure](../spec/appendix_a_lexical.md#literal-tokens) currently restricts `CHAR` and `STRING` literals to single-line unescaped characters excluding the delimiter and backslash, leaving escape sequences and remaining lexical details in [Open lexical decisions](../spec/appendix_a_lexical.md#open-lexical-decisions).

In practice, realistic Chirp programs—including [examples/with_proposals/lexer.chirp](../../examples/with_proposals/lexer.chirp)—already rely on escaped characters such as `'\n'`, `'\r'`, `'\t'`, `'\\'`, `'\''`, `'\"'`, and `\u{...}`.

## Goals

- Specify standard character and string escape sequences in [appendix_a_lexical.md](../spec/appendix_a_lexical.md) so code handling whitespace, delimiters, quotes, and arbitrary Unicode scalar *values* can be written without awkward workarounds.
- Resolve the remaining lexical specifications needed for stable Dynamic Chirp source files.

## Open questions

- **Supported escape forms:** Confirm the exact set of simple escapes (`\n`, `\r`, `\t`, `\\`, `\'`, `\"`, `\0`), Unicode scalar escapes (`\u{...}` with 1–6 hex digits excluding surrogates), and whether hex byte escapes (`\x..`) should be excluded (since `string` is a sequence of Unicode code points, not raw bytes).
- **Multiline and raw strings:** Should `STRING` literals allow unescaped newlines, or should multiline / raw string literals have separate delimiter syntax?
- **Numeric literal formats:** Should `INTEGER` literals support hexadecimal (`0x...`), binary (`0b...`), octal (`0o...`), and `_` digit separators?
- **Unicode and whitespace rules:** Which Unicode version defines `XID_Start` / `XID_Continue`, whether identifiers are NFC-normalized or compared by raw code points, and which exact whitespace/newline code points separate tokens?

## Dependencies

- **Upstream:** None.
- **Downstream:** None.

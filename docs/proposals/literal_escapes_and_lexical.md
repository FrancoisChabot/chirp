# Remaining lexical decisions

The v0.1 character and string escapes are specified in [Literal tokens](../spec/appendix_a_lexical.md#literal-tokens).

## Open questions

- **Multiline and raw strings:** Should `STRING` literals allow unescaped newlines, or should multiline / raw string literals have separate delimiter syntax?
- **Numeric literal formats:** Should `INTEGER` literals support hexadecimal (`0x...`), binary (`0b...`), octal (`0o...`), and `_` digit separators?
- **Unicode and whitespace rules:** Which Unicode version defines `XID_Start` / `XID_Continue`, whether identifiers are NFC-normalized or compared by raw code points, and which exact whitespace/newline code points separate tokens?

## Dependencies

- **Upstream:** None.
- **Downstream:** None.

# Lexical rules for v0.1

Proposed additions to [Appendix A](../spec/appendix_a_lexical.md#literal-tokens). The escape table and scalar checks already specified there apply to both quoted forms.

## Source and names

Decode the entire module as UTF-8. Malformed input is a lexical **error**, including in comments. Outside literals and comments, the separators are exactly U+0020, U+0009, LF and CR. CRLF counts as one line ending, as does a lone CR or LF. Each ends a line comment. A byte-order mark has no special treatment. U+00A0 and U+2028 are ordinary scalars in a quoted string and are lexical **errors** where a separator is needed.

Use the Unicode 18.0 XID_Start and XID_Continue tables with Appendix A's optional leading ASCII underscore. Compare the original code point sequences case-sensitively, without normalization, for lookup, field names, labels and keyword recognition. Thus the single scalar é and the sequence e plus U+0301 can name two bindings. Scan the whole identifier before recognizing a keyword or ASCII operator.

## Literals

INTEGER is a maximal run of ASCII decimal digits interpreted in base ten with arbitrary precision. Leading zeros are permitted. A minus sign is a separate operator. Hexadecimal, binary, octal, fractional and exponent forms and digit separators have no literal syntax in v0.1. For example, `0x10` scans as integer `0` followed by identifier `x10` and is invalid as a single expression. The two dots in `01..3` start the range operator.

Both quote delimiters enclose a single source line. A raw CR or LF before the closing delimiter is a lexical **error**, including immediately after a backslash. Use the existing newline escape to include LF in a value. Raw and triple-quoted forms introduce no additional token classes. After escape decoding, a character literal MUST contain exactly one scalar. These source restrictions apply independently of the values that computations can construct.

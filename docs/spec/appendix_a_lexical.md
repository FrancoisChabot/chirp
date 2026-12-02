# Appendix A. Lexical structure

## Source text and token boundaries

- A Chirp module MUST be valid UTF-8 in its entirety, including comments. A byte-order mark has no special treatment.
- Outside literals and comments, the separators are exactly space (U+0020), horizontal tab (U+0009), LF (U+000A), and CR (U+000D). CRLF, lone CR, and lone LF each count as one line ending. A line ending does not terminate a statement.
- Outside character and string literals, two consecutive slashes (`//`) introduce a comment extending to the next line ending or the end of the module.

Read the longest matching token at each position. For example, `0..=255` has three tokens, the integer `0`, the closed-range operator `..=`, and the integer `255`; `let zero = ==0;` lexes `=` followed by `==` and `0`.

## Identifiers and word tokens

- An identifier consists of
  - an optional ASCII underscore,
  - one Unicode `XID_Start` code point,
  - and zero or more Unicode `XID_Continue` code points.
- Use the Unicode 18.0 tables for both identifier properties.
- Name lookup and comparisons of identifiers, field names, labels, and keyword spellings use the original code point sequences, case-sensitively and without normalization. For example, `é` and `e` followed by U+0301 can name distinct bindings.
- Ordinary modules may use identifiers beginning with an underscore. Only the interpreter and bootstrap may define them.
- A control label (`LABEL`) consists of `#` followed immediately by an identifier (an optional `_`, one `XID_Start`, and zero or more `XID_Continue`). Labels beginning with `#_` are reserved and MUST NOT be used in ordinary modules.

Scan the entire word before classifying it. The following spellings have grammatical roles when they form a complete word.

| Role | Spellings |
| --- | --- |
| Declaration and binding modifiers | `let`, `pub`, `mut`, `final` |
| Nature, trait, shape, lambda, signature, and mutual group forms | `struct`, `enum`, `trait`, `impl`, `has`, `fn`, `mutual` |
| Block and selection | `do`, `if`, `else`, `match` |
| Iteration and loop control | `for`, `in`, `while`, `break`, `continue` |
| Function control | `return` |
| Transient ASCII spellings of set operators | `_in` (`∈`), `_notin` (`∉`), `_union` (`∪`), `_inter` (`∩`) |

Other identifier spellings produce the token class `IDENT`. Thus `_in` represents one operator, while `_input` is one identifier. The bootstrap supplies ordinary bindings for `true`, `false`, `bool`, `int`, and `_any`. Their meaning follows from name lookup.

## Literal tokens

| Token class | Source form | Examples |
| --- | --- | --- |
| `INTEGER` | One or more ASCII decimal digits | `0`, `255` |
| `CHAR` | One decoded scalar value between single quotes | `'a'` |
| `STRING` | Zero or more decoded scalar values between double quotes | `""`, `"__chirp_boot"`, `"//"` |

An `INTEGER` is a maximal run of ASCII decimal digits interpreted in base ten with arbitrary precision. Leading zeros are permitted. A leading minus is a separate token, as in `-128..=127`. Numeric bases other than decimal, fractions, exponents, and digit separators have no literal syntax. For example, `0x10` yields the integer token `0` followed by the identifier `x10`, which cannot form one expression. The two dots in `01..3` form the range operator.

In these quoted forms the closing quote matches the opening delimiter. A raw CR or LF before the closing delimiter is a lexical **error**, including immediately after a backslash. An unescaped scalar may be any scalar except the delimiter, backslash, CR or LF. For example, U+00A0 and U+2028 are valid inside strings and are lexical **errors** where a separator is needed. Both literal forms decode `\n`, `\r`, `\t`, `\\`, `\'`, `\"`, and `\0` as LF, CR, tab, backslash, single quote, double quote, and NUL respectively. A Unicode escape `\u{H...}` MUST contain one to six ASCII hexadecimal digits denoting a scalar from U+0000 through U+D7FF or U+E000 through U+10FFFF. Any other escape is a lexical **error**. A character literal MUST decode to exactly one scalar. Raw and triple-quoted literals have no additional token classes. These restrictions apply to source literals independently of the values that computations can construct.

## Operators and punctuation

| Role | Tokens |
| --- | --- |
| Grouping, calls, indexing, and braced forms | `(` `)` `[` `]` `{` `}` |
| Member access, list separators, and statement termination | `.` `,` `;` |
| Constraint, assignment, and predicate clause | `:` `=` &#124; |
| Dereference set | `@` |
| Arrow body (functions, lambdas, and match arms) | `=>` |
| Signature result | `->` |
| Pipe | `\|>` |
| Arithmetic | `+` `-` `*` `/` `%` |
| Compound assignment | `+=` `-=` `*=` `/=` `%=` |
| Boolean operations, sameness tests, and sameness sets | `!` `&&` `\|\|` `==` `!=` |
| Ordering comparisons and one-sided ranges | `<` `<=` `≤` `>` `>=` `≥` |
| Belonging and non-belonging | `∈` `∉` |
| Complement, union, intersection, and difference | `~` `∪` `∩` <code>&#92;</code> |
| Half-open and closed ranges | `..` `..=` |
| Record spread | `...` |

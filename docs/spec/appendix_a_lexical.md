# Appendix A. Lexical structure

## Source text and token boundaries

- A Chirp module is UTF-8. 
- Spaces, horizontal tabs, and line breaks separate tokens. 
- A newline does not terminate a statement. 
- Outside character and string literals, two consecutive slashes (`//`) introduce a comment extending to the end of the line or the end of the module.

Read the longest matching token at each position. For example, `0..=255` has three tokens, the integer `0`, the closed-range operator `..=`, and the integer `255`; `let zero = ==0;` lexes `=` followed by `==` and `0`.

## Identifiers and word tokens

- An identifier consists of 
  - an optional ASCII underscore, 
  - one Unicode `XID_Start` code point,
  - and zero or more Unicode `XID_Continue` code points. 
- Comparison is case-sensitive. 
- Ordinary modules may use identifiers beginning with an underscore. Only the interpreter and bootstrap may define them.

Scan the entire word before classifying it. The following spellings have grammatical roles when they form a complete word.

| Role | Spellings |
| --- | --- |
| Declaration and binding modifiers | `let`, `pub`, `mut`, `final` |
| Nature, trait, shape, lambda, signature, and mutual group forms | `struct`, `enum`, `trait`, `impl`, `has`, `fn`, `mutual` |
| Block and selection | `do`, `if`, `else`, `match` |
| Iteration and loop control | `for`, `while`, `break`, `continue` |
| Transient ASCII spellings of set operators | `_in` (`∈`), `_notin` (`∉`), `_union` (`∪`), `_inter` (`∩`), `_subseteq` (`⊆`), `_subset` (`⊂`) |

Other identifier spellings produce the token class `IDENT`. Thus `_in` represents one operator, while `_input` is one identifier. The bootstrap supplies ordinary bindings for `true`, `false`, `bool`, `int`, and `_any`. Their meaning follows from name lookup.

## Literal tokens

| Token class | Source form covered by the draft | Examples |
| --- | --- | --- |
| `INTEGER` | One or more ASCII decimal digits | `0`, `255` |
| `CHAR` | One unescaped character between single quotes | `'a'` |
| `STRING` | Zero or more unescaped characters between double quotes | `""`, `"__chirp_boot"`, `"//"` |

In these quoted forms the closing quote matches the opening delimiter. The unescaped forms above cover single-line contents excluding the delimiter and backslash. A leading minus is a separate token, as in `-128..=127`.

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
| Belonging, non-belonging, inclusion, and proper inclusion | `∈` `∉` `⊆` `⊂` |
| Complement, union, intersection, and difference | `~` `∪` `∩` <code>&#92;</code> |
| Half-open and closed ranges | `..` `..=` |
| Record spread | `...` |

## Open lexical decisions

The draft leaves the Unicode version, identifier normalization, and additional whitespace and line endings open. Literal escapes, multiline strings, numeric bases, digit separators, and exponent notation also await specification.

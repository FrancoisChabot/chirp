# F-strings

Status — Draft. Adoption depends on standard-library string formatting primitives (TBD).

An f-string is a primary expression written `f"..."`. It combines literal text and the formatted values of embedded Chirp expressions into a value of nature `string`.

```chirp
let receipt(customer: string, count: int) => f"{customer} ordered {count} items.";
let literal_braces = f"{{ready}}"; // "{ready}"
let braced_label(label: string) => f"{{{label}}}";
let record_field = f"id: { {id = 7}.id }";
let greeting(name: string, ready: bool) => f"Hello, {if (ready) { name } else { "guest" }}!";
```

## Source form

At a token boundary, the exact prefix `f"` starts an f-string. The expression ends at the next unescaped `"` in literal text. Literal text follows the existing double-quoted string rules for escapes and raw line endings. In literal text, `{{` and `}}` yield one literal brace each, a single `{` starts a field, and a single `}` is a lexical **error**. Escape sequences are consumed before scanning for the next delimiter, so `\u{7B}` yields a literal `{`. [Lexical structure](../../spec/appendix_a_lexical.md#literal-tokens)

A field contains exactly one ordinary `<expression>` followed by its closing `}`. Inside the field, ordinary lexical and syntactic rules apply, including whitespace, line endings, comments, quoted literals, and nested f-strings. Braces inside nested expressions or literals follow the rules for those forms. A field ends at its own closing brace, then scanning resumes in literal text. The `{{` and `}}` rules apply only in literal text. Empty fields, missing delimiters, and tokens left over after parsing the field expression are syntax **errors**. [Grammar](../../spec/appendix_b_grammar.bnf)

## Evaluation

Process the text and fields from left to right. For each field, evaluate its expression once in the surrounding lexical scope and in a value context. Immediately pass the yielded value to the designated standard-library default formatting operation. On normal completion the operation yields a string. Append its characters verbatim and then proceed to the next segment. If expression evaluation or formatting diverges, raises a **panic**, or encounters an **error**, evaluation stops at that field with the same outcome. The yield requirement for each field applies even when the f-string is used in statement position. [Value and statement contexts](../../spec/02_exec_model.md#value-and-statement-contexts)

The result on normal completion is the concatenation of all segments in source order. An f-string with zero fields yields just the decoded literal text, or the empty string when there is no text. Static Chirp applies the usual checks to each reachable field expression and formatting operation. The result constraint is a subset of `string`.

## Standard-library dependency

The standard library will define the formatting entry point, how it is made available to f-strings, the values it accepts, their default representations, and how it reports formatting failures. The formatting operation is designated by the language and independent of local bindings. Its interface must supply the constraints needed to check a field in Static Chirp.

The field grammar is `{expr}`. An expression can call an explicit standard-library formatter once that API exists. Inline format directives can be considered alongside the library’s formatting interface.

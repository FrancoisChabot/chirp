# `std/unicode`: Unicode character sets, predicates, and scalar values

Status — Draft.

Provide a standard `std/unicode` module exposing Unicode character classification *sets*, boolean predicates, and `char` ↔ Unicode scalar value conversions.

## Motivation

The [lexer design target](../../design_targets/lexer.chirp) needs Unicode `XID_Start` and `XID_Continue` classification to scan Chirp identifiers and labels in accordance with [Appendix A](../../spec/appendix_a_lexical.md#identifiers-and-word-tokens) (pinned to Unicode 18.0). It also defers Unicode scalar value validation for `\u{...}` escapes because Chirp has no standard scalar-value *set* or integer-to-`char` conversion.

In Chirp, character classes are most idiomatic as first-class *sets* (usable directly with `∈`, `∪`, `∩`, `\`, `@`, and `match`), paired with boolean predicates for higher-order callbacks:

```chirp
let unicode = _import("std/unicode");

let word_start = {'_'} ∪ unicode.xid_start;

// Directly composable with dereference sets on std/string.Iter:
while (cur ∈ @unicode.xid_continue) {
    cur += 1;
}

// Scalar-value validation without sentinel wrappers:
if (n ∈ unicode.scalar_value) {
    let ch = unicode.from_code_point(n);
    ...
}
```

## Bootstrap intrinsics

Add *pure*, terminating *value producers* to `lib/chirp/boot/03_stdlib_support.chirp`:

- `_unicode_is_xid_start(pos c: char): bool` (`unicode.is_xid_start`) — Unicode 18.0 `XID_Start` property (matching [Appendix A](../../spec/appendix_a_lexical.md#identifiers-and-word-tokens)).
- `_unicode_is_xid_continue(pos c: char): bool` (`unicode.is_xid_continue`) — Unicode 18.0 `XID_Continue` property (matching [Appendix A](../../spec/appendix_a_lexical.md#identifiers-and-word-tokens)).
- `_unicode_is_whitespace(pos c: char): bool` (`unicode.is_whitespace`) — Unicode `White_Space` property.
- `_unicode_is_alphabetic(pos c: char): bool` (`unicode.is_alphabetic`) — Unicode `Alphabetic` property.
- `_unicode_is_numeric(pos c: char): bool` (`unicode.is_numeric`) — Unicode `Numeric` general categories (`Nd`, `Nl`, `No`).
- `_unicode_is_lowercase(pos c: char): bool` (`unicode.is_lowercase`) — Unicode `Lowercase` property.
- `_unicode_is_uppercase(pos c: char): bool` (`unicode.is_uppercase`) — Unicode `Uppercase` property.
- `_unicode_is_control(pos c: char): bool` (`unicode.is_control`) — Unicode `Cc` general category.
- `_char_code_point(pos c: char): u32` (`char.code_point`) — yields the integer Unicode scalar value of `c`.
- `_char_from_code_point(pos cp: (0..=55295) ∪ (57344..=1114111)): char` (`char.from_code_point`) — yields the `char` whose Unicode scalar value is `cp`.

## Module API (`std/unicode`)

### Scalar values and conversions

- `let pub final scalar_value = (0..=55295) ∪ (57344..=1114111);` — the exact *set* of integer Unicode scalar values (`U+0000..=U+D7FF` and `U+E000..=U+10FFFF`, excluding UTF-16 surrogates `U+D800..=U+DFFF`).
- `code_point(pos c: char): scalar_value` — yields the Unicode scalar value of `c` (e.g., `code_point('A') == 65`).
- `from_code_point(pos cp: scalar_value): char` — yields the `char` corresponding to `cp` (e.g., `from_code_point(65) == 'A'`). Passing an integer outside `scalar_value` (such as a surrogate or a negative integer) is an **error**.

Constraining `from_code_point`'s parameter to `scalar_value` avoids returning `optional(char)`: callers with an unconstrained `int` test `n ∈ unicode.scalar_value` first, and flow-sensitive refinement proves the call safe.

### Predicates

Each predicate is a *pure*, terminating function of signature `(pos c: char) -> bool`:

- `is_xid_start(pos c: char): bool`
- `is_xid_continue(pos c: char): bool`
- `is_whitespace(pos c: char): bool`
- `is_alphabetic(pos c: char): bool`
- `is_numeric(pos c: char): bool`
- `is_alphanumeric(pos c: char): bool` — defined as `is_alphabetic(c) || is_numeric(c)`.
- `is_lowercase(pos c: char): bool`
- `is_uppercase(pos c: char): bool`
- `is_control(pos c: char): bool`

### Character *sets*

Each character *set* is exported as a `let pub final` *set* over `char`. Because `char` is finite-enumerable and every backing predicate is *pure* and terminating, each *set* is certified finite-enumerable:

- `ascii` (`'\u{0}'..='\u{7F}'`)
- `xid_start` (`{ c: char | is_xid_start(c) }`)
- `xid_continue` (`{ c: char | is_xid_continue(c) }`)
- `whitespace` (`{ c: char | is_whitespace(c) }`)
- `alphabetic` (`{ c: char | is_alphabetic(c) }`)
- `numeric` (`{ c: char | is_numeric(c) }`)
- `alphanumeric` (`{ c: char | is_alphanumeric(c) }`)
- `lowercase` (`{ c: char | is_lowercase(c) }`)
- `uppercase` (`{ c: char | is_uppercase(c) }`)
- `control` (`{ c: char | is_control(c) }`)

## Design notes

- **Both *sets* and predicates**: Exporting both `xid_start` and `is_xid_start` lets *set*-based code compose directly (`{'_'} ∪ unicode.xid_start`, `cur ∈ @unicode.xid_continue`, `match (c) { unicode.whitespace => ... }`) without wrapping predicates by hand, while still supporting callback APIs (`seq.filter(chars, unicode.is_alphabetic)`) and direct boolean tests.
- **Unicode version alignment**: `is_xid_start` and `is_xid_continue` use the exact Unicode 18.0 tables required by [Appendix A](../../spec/appendix_a_lexical.md#identifiers-and-word-tokens) (already pinned in the interpreter via `unicode-ident`), ensuring a Chirp-written lexer matches the specification on every code point. The remaining general-property predicates follow the Unicode standard definitions via the host runtime's Unicode tables in v0.2.
- **Why 1-to-1 `char` case conversion is omitted**: Full Unicode case mapping is not 1-to-1 on single scalar values (for example, `'ß'` uppercases to `"SS"`). Providing a lossy `char -> char` `to_lower` / `to_upper` would bake in an un-idiomatic Unicode trap; full string-returning case conversion (`string -> string`) is deferred to a follow-up proposal (`std/unicode` or `std/text`).

## Scope and future additions

v0.2 covers scalar-value conversions and single-character classification. String-level case mapping/folding, normalization (NFC/NFD), and grapheme segmentation are deferred to post-v0.2 proposals.

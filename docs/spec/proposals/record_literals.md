STATUS: Draft

# Proposal: Canonical Record Literals (`record { ... }`)

> [!Note]
> This proposal introduces no changes to the data model ([01_data_model.md](../01_data_model.md)). Every *record* remains an immutable finite unordered collection of uniquely keyed *values* of the built-in `_record` *nature*.

## Motivation

In [Appendix B](../appendix_b_grammar.bnf) and [01_data_model.md](../01_data_model.md#enumerated-sets), `{}` unconditionally denotes the empty *enumerated set*. Non-empty braced forms with `name = value` entries denote *records*, leaving no surface syntax to construct an empty *record*.

Empty *records* are required across Dynamic Chirp:

- Passing an empty argument *record* to `_invoke` for a zero-parameter *callable* whose *parameter space* is `shape {}`.
- Returning an empty *parameter defaults* *record* from a user-defined `_Callable` *implementation* that has no defaulted parameters ([01_data_model.md](../01_data_model.md#callable)).
- Supplying an empty defaults *record* to `_make_struct` (for instance in [constructive_definition_factories.md](constructive_definition_factories.md), where `defaults = {}` would otherwise pass an empty *enumerated set*).
- Passing an empty *record* value to construct a zero-slot or all-defaulted `struct` from a computed *record*.

Making `record { ... }` the canonical *record* literal mirrors Chirp's other keyword-prefixed braced forms (`struct {}`, `shape {}`, `enum {}`, `do {}`) while preserving `{ label = value, ... }` as concise sugar for non-empty *records*.

## Syntax and evaluation

- **Canonical form:** `record {}` constructs the empty *record*, and `record { k1 = e1, k2 = e2, ... }` (with an optional trailing comma) constructs a *record* with the given fields.
- **Non-empty sugar:** A non-empty braced field list `{ k1 = e1, ... }` (containing at least one `IDENT "=" <expression>` entry) lowers directly to `record { k1 = e1, ... }`, with identical evaluation, *nature* (`_record`), *sameness*, and *value-range*.
- **Empty braces unchanged:** `{}` continues to construct the empty *enumerated set*. Consequently, `{} == record {}` is `false`, `record {} ∈ shape {}` is `true`, `{} ∈ shape {}` is `false`, and `record {} ∈ _record` is `true`.
- **Uniqueness and evaluation order:** Field keys MUST be pairwise distinct within a *record* literal; duplicate keys are an **error**. Each field value expression evaluates once in source order in a value context.

```chirp
let empty = record {};
empty ∈ _record;                 // true
empty ∈ shape {};                // true
empty == {};                     // false

let pt = record { x = 1, y = 2 };
pt == { x = 1, y = 2 };          // true

let ping() => "pong";
_invoke(callee=ping, args=record {}); // "pong"

// A user-defined _Callable with no defaulted parameters returns `record {}`
// from its `param_defaults` operation.
```

## Lexical and grammar changes

### Lexical structure ([appendix_a_lexical.md](../appendix_a_lexical.md))

Reserve `record` as a word token under the "Nature, shape, lambda, and signature forms" role alongside `struct`, `enum`, `shape`, `fn`, and `sig`. `record` is no longer a valid `IDENT`.

### Grammar ([appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

Add `<record-literal>` and include it in `<primary>`, keeping `"{" <fields> <trailing-comma> "}"` in `<braced-literal>` as non-empty sugar:

```bnf
<primary> ::= IDENT | "." IDENT | INTEGER | CHAR | STRING | "(" <expression> ")"
            | <braced-literal> | <record-literal> | <struct-definition>
            | <enum-definition> | <shape-expression> | <value-block>
            | <value-if> | <value-match>
            | <control-lambda-literal> | <signature-expression>

<record-literal> ::= "record" "{" "}" | "record" "{" <fields> <trailing-comma> "}"
```

## Interactions and migration

- **[constructive_definition_factories.md](constructive_definition_factories.md):** The default argument for `_make_struct`'s `defaults` parameter becomes `record {}` instead of `{}`.
- **[value_updates_and_destructuring.md](value_updates_and_destructuring.md):** Functional record updates can adopt `record { ..base, field = val }` (and `record { ..base }` to project a *struct-value* to a plain *record*) alongside `{ ..base, field = val }`.
- **Identifier migration:** Reserving `record` as a keyword requires renaming existing identifier uses of `record`. At the time of writing, these are `let record : has_y = fields;` in [02_exec_model.md](../02_exec_model.md#bindings-and-constraints) and `let record(v: int)` in [control_fn_statement_in_value_context_error.chirp](../../../tests/conformance/function/control_fn_statement_in_value_context_error.chirp).

## Implementation testing

- Verify `record {} ∈ _record`, `record {} ∈ shape {}`, `{} ∉ _record`, `{} ∉ shape {}`, and `record {} != {}`.
- Verify `record { a = 1, b = 2 } == { a = 1, b = 2 }`, trailing commas in `record { a = 1, }`, and that reordering fields preserves *sameness*.
- Verify duplicate field keys in `record { a = 1, a = 2 }` produce an **error**, and field expressions evaluate left-to-right in a value context (including side effects and trapping on a no-value expression).
- Verify `_invoke` succeeds on a zero-parameter *callable* with `args = record {}` and fails when passed `args = {}`.
- Verify `record` is rejected as a binding, parameter, or function identifier.

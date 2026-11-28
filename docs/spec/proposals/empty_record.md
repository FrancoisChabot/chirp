STATUS: Draft

# Proposal: Bootstrap Empty Record Binding (`_empty_record`)

> [!Note]
> This proposal introduces no changes to the data model ([01_data_model.md](../01_data_model.md)), lexical rules, or grammar ([appendix_b_grammar.bnf](../appendix_b_grammar.bnf)). It is a zero-keyword alternative to [record_literals.md](record_literals.md).

## Motivation

In [01_data_model.md](../01_data_model.md#enumerated-sets) and [appendix_b_grammar.bnf](../appendix_b_grammar.bnf), `{}` unconditionally denotes the empty *enumerated set*, while non-empty `{ label = value, ... }` literals construct *records*. That leaves no surface way to produce the empty *record* value, which Dynamic Chirp requires in several protocol and meta-programming contexts:

- Supplying `args` to `_invoke` for a zero-parameter *callable* whose *parameter space* is `shape {}`.
- Returning an empty *parameter defaults* *record* from a user-defined `_Callable` *implementation* with no defaulted parameters ([01_data_model.md](../01_data_model.md#callable)).
- Providing an empty default for `_make_struct`'s `defaults` parameter in [constructive_definition_factories.md](constructive_definition_factories.md) (where `defaults = {}` would otherwise supply an empty *enumerated set*).
- Constructing a zero-slot or all-defaulted `struct` from a computed *record* value.

Because empty *records* arise almost exclusively in protocol, bootstrap, and staging code rather than everyday data literals, exposing `_empty_record` from the standard bootstrap solves the gap cleanly without reserving `record` as a keyword or adding new punctuation.

## Bootstrap binding (`04_bootstrapped_environment.md` and `lib/chirp/boot/00_fundamental.chirp`)

Expose `_empty_record` in [00_fundamental.chirp](../../../lib/chirp/boot/00_fundamental.chirp) alongside `_record`:

```chirp
let pub final _empty_record = _import(key="values.empty_record", format="__chirp_boot");
```

- **Value and *nature*:** `_empty_record` holds the unique empty *record* *value* of built-in *nature* `_record`, containing zero key-value pairs.
- **Set belonging and *sameness*:**
  - `_empty_record ∈ _record` is `true`.
  - `_empty_record ∈ shape {}` is `true` (and `{} ∈ shape {}` is `false`).
  - `_empty_record == {}` is `false`.
  - `_empty_record` is the *same* as any empty *record* produced internally (such as `param_defaults` of a lambda with no parameter defaults).
- **Value-range:** The identifier `_empty_record` has the singleton *value-range* `{_empty_record}`.
- **Unshadowability and zero keyword cost:** Because `_empty_record` is declared `pub final` and begins with `_`, ordinary modules cannot redefine or shadow it, and `record` remains an ordinary user identifier.

```chirp
_empty_record ∈ _record;                 // true
_empty_record ∈ shape {};                // true
_empty_record == {};                     // false

let ping() => "pong";
_invoke(callee=ping, args=_empty_record); // "pong"

// A user-defined _Callable with no defaulted parameters returns `_empty_record`
// from its `param_defaults` operation.

// `record` remains usable as a regular identifier:
let record = "sweet";
```

## Interactions

- **[record_literals.md](record_literals.md):** Mutually alternative proposals for the same gap. `_empty_record` keeps `record` unreserved and adds no grammar rules; `record { ... }` provides a keyword-prefixed literal form.
- **[constructive_definition_factories.md](constructive_definition_factories.md):** If `_empty_record` is adopted instead of `record { ... }`, `_make_struct`'s empty default becomes `defaults = _empty_record` rather than `defaults = {}`.
- **[value_updates_and_destructuring.md](value_updates_and_destructuring.md):** Functional record updates compose cleanly with `_empty_record` (for example, `{ .._empty_record, a = 1 }` yields `{ a = 1 }`).

## Implementation testing

- Verify `_empty_record ∈ _record`, `_empty_record ∈ shape {}`, `{} ∉ _record`, `{} ∉ shape {}`, and `_empty_record != {}`.
- Verify `_empty_record` is the *same* as the `param_defaults` *record* returned for a lambda with no defaulted parameters.
- Verify `_invoke` succeeds on a zero-parameter *callable* when given `args = _empty_record` and fails when given `args = {}`.
- Verify `_empty_record` cannot be shadowed or reassigned in ordinary modules, and that `record` remains valid as a binding, parameter, and function identifier.

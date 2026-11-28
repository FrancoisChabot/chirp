STATUS: Draft

# Proposal: Replacing the `shape` Keyword with `has`

> [!Note]
> This proposal makes no changes to the data model ([01_data_model.md](../spec/01_data_model.md#shapes)) or execution model ([02_exec_model.md](../spec/02_exec_model.md)). *Shape* remains the conceptual term in the specification and `_shape` remains the built-in *nature*, just as `fn` constructs a *computation* of *nature* `_lambda`.

## Motivation

- **Reclaim `shape` as an identifier:** `shape` is a frequent domain identifier in geometry, graphics, UI, and tensor or array code (`let shape = ...`, `tensor.shape`). Reserving it forces awkward renaming in everyday programs.
- **Better readability and lower collision risk:** `has` is short (three letters), rarely appears as a variable or field name (zero code uses across `lib/`, `examples/`, and `tests/`), and reads naturally in constraints, belonging tests, and set algebra (`who: has { name: string }`, `joe ∈ has { name: string }`, `has { position: vec3 } \ has { private: _any }`), directly conveying structural openness (additional fields remain permitted).

## Syntax and semantics

Replace `shape {}` and `shape { f1: C1, ... [| p] }` with `has {}` and `has { f1: C1, ... [| p] }`.

Field *constraint* evaluation order, `| predicate` capture and scope rules, *sameness*, and belonging behavior remain identical to [Shapes](../spec/01_data_model.md#shapes) and [Structs, enums, and definition sites](../spec/03_core_language.md#structs-enums-and-definition-sites). The built-in *shape nature* remains `_shape` (`let pub final _shape = _nature_of(has {});` in [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp)).

```chirp
let named      = has { name: string };
let span       = has { min: int, max: int | min != max };
let public_pos = has { position: vec3 } \ has { private: _any };

let greet(who: has { name: string }) => _print(who.name);
has {} ∈ _shape; // true

// `shape` is now a normal user identifier:
let shape = Circle({ radius = 5 });
```

## Lexical and grammar changes

### Lexical structure ([appendix_a_lexical.md](../spec/appendix_a_lexical.md))

Replace `shape` with `has` in the reserved word table under "Nature, shape, lambda, and signature forms" (leaving `struct`, `enum`, `has`, `fn` alongside `sig` unless [fn_signature_syntax.md](fn_signature_syntax.md) is also adopted). `shape` becomes an ordinary `IDENT`. Under whole-word longest-match scanning, compound identifiers such as `has_prefix_at` remain ordinary `IDENT` tokens.

### Grammar ([appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf))

Update `<shape-expression>` to:

```bnf
<shape-expression> ::= "has" "{" "}" | "has" "{" <shape-fields> <record-tail> "}"
```

`<shape-fields>`, `<record-tail>`, and `<primary>` remain unchanged.

## Interactions and migration

- **[tuples.md](../spec/01_data_model.md#built-in-natures):** Positional tuple *shape* expressions (`shape [A, B]` and `shape []`) update correspondingly to `has [A, B]` and `has []`.
- **[constructive_definition_factories.md](../spec/02_exec_model.md#definition-factories-and-origins):** `has { ... }` desugars to `_make_shape(...)` identically to `shape { ... }`.
- **Migration:** Existing `shape {` expressions in [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) (`let pub final _shape = _nature_of(has {});`), specification documents, examples, and conformance tests update mechanically to `has {`. No existing code identifiers in `lib/`, `examples/`, or `tests/` collide with `has`.

## Implementation testing

- Verify `has {}`, `has { name: string }`, and `has { min: int, max: int | min != max }` construct *shapes* of *nature* `_shape` with unchanged belonging, *sameness*, and predicate evaluation behavior.
- Verify `has { position: vec3 } \ has { private: _any }` and `let f(): has { x: int } { { x = 1 } }` parse and evaluate cleanly.
- Verify `shape` is accepted as a binding, parameter, function, and field identifier.
- Verify `has` is rejected as an identifier, while `has_prefix_at` and similar prefixed identifiers remain valid.

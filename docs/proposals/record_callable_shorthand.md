STATUS: Draft

# Proposal: Callable-Slot Shorthand in Record Literals

> [!Note]
> This draft outlines the proposed parser lookahead direction for callable-slot shorthand in record literals, deferred from trait/implementation syntax (`trait`, `impl T for N { ... }`, and `T[N]`, implemented in the interpreter and pending spec sync into [Traits](../spec/01_data_model.md#traits)).

## Problem

`impl T for N { ... }` blocks support `name(params) [: R] body` shorthand for callable slots, desugaring to `name = fn(params) [: R] body`. Ordinary *record* literals (`{ ... }`) currently only accept `IDENT "=" <expression>` entries, creating an asymmetry between `impl` entries and *record* literals.

## Goals

- Allow `name(params) [: R] body` entries inside ordinary *record* literals (e.g., `{ add(pos a: int, pos b: int) => a + b }`), matching `impl` blocks symmetrically and inheriting `pos` parameters via `<parameter-list>` from [Explicit Positional Arguments](explicit_positional_arguments.md) (and automatically inheriting any future `<opt-result-constraint>` extensions such as [Parameter-Dependent Result Constraints](dependent_result_constraints.md)).
- Keep *record* literal evaluation order, capture semantics, and comma separation consistent with [02_exec_model.md](../spec/02_exec_model.md) and [03_core_language.md](../spec/03_core_language.md).

## Proposed direction

- **Parser lookahead in `<braced-literal>`:** Disambiguate callable record slots (`{ f(x) => ... }`, `{ f(x) { ... } }`) from call expressions inside *enumerated sets* (`{ f(x) }`) via parser lookahead past `<parameter-list> <opt-result-constraint>` for `<fn-body>`, avoiding extra marker syntax.

## Open questions

- **Empty and single-entry records:** Confirm that `{ f() => 1 }` and `{ f() { 1 }, }` parse unambiguously as *records* rather than *enumerated sets* or *predicate sets*, and check interaction with [arrow function bodies](../spec/03_core_language.md#lambdas-calls-and-signatures).
- **Formatting:** Confirm canonical formatting rules for multi-line and single-line callable entries in *record* literals.

## Dependencies

- **Upstream:**
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — callable entries in record literals inherit `pos` via `<parameter-list>`.
- **Downstream:** None.

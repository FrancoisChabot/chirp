STATUS: Draft

# Proposal for Mandatory Mutable Binding Constraints

## Problem

The initializer of a mutable binding supplies its first value. Under inference-based rules, its *value-range* also determines what the binding may hold for the rest of its lifetime: `let mut i = 0` infers `{0}`, so the declaration succeeds and a later `i += 1` raises an **error**. Replacing `0` with a call to `zero(): int` would infer `int` and allow the increment, even though the initial value is still `0`. A warning on singleton inference would catch the first example while leaving the binding's constraint dependent on how the initializer is written.

## Proposed rule

Every `let` that introduces a *mutable binding* MUST explicitly declare its *constraint* with `: C`. The same requirement applies to each `mut` item in a destructuring declaration, including renamed items. An omitted mutable constraint is a syntax **error**, diagnosed at the declaration before evaluation. Immutable bindings may still omit their constraints. [Declarations and scope](../spec/03_core_language.md#declarations-and-scope) · [Destructuring](../spec/03_core_language.md#record-struct-and-enum-destructuring)

Evaluate `C` once according to the ordinary rules for constraint annotations. It MUST yield a *set*, which serves as the binding's constraint throughout its lifetime. The initializer and every assigned value MUST belong to that set under the existing initialization and reassignment rules. `_any` and singleton sets are valid explicit constraints. [Bindings and constraints](../spec/02_exec_model.md#bindings-and-constraints)

```chirp
let mut i: int = 0;
i += 1;

let mut byte: u8 = 0;
byte += 1;

let {count = mut total: int, label} = {count=0, label="items"};
total += 1;
```

`let mut i = 0` and `let {mut count, label} = row` are syntax **errors** under this proposal.

## Adoption

This rule supersedes the earlier mutable-binding inference section of [Dynamic Runtime Proofs](dynamic_runtime_proofs.md#minimum-runtime-proofs), whose minimum runtime proofs stand independently. On adoption, update the declaration rules, grammar, guide, interpreter, and conformance cases, and retire the `singleton-mut-constraint` warning pass and its test suite ([singleton_mut_constraint_tests.rs](../../tests/singleton_mut_constraint_tests.rs)), which only applied to unannotated `mut` bindings. Migrate unannotated mutable bindings by choosing a constraint for the values they may hold across all assignments. (Combining `pub` with per-item `mut` in destructuring, such as `let pub { mut x: int } = expr;`, is disallowed alongside `pub mut` under [Module Model, `_import`, and Declaration Modifiers](modules_and_declaration_modifiers.md#module-values-caching-and-modifiers).)

## Dependencies

- **Upstream:** None.
- **Downstream:**
  - [Module Model, `_import`, and Declaration Modifiers](modules_and_declaration_modifiers.md) — incorporates the mandatory `: C` requirement for `mut` declarations.
  - [Dynamic Runtime Proofs](dynamic_runtime_proofs.md) — historical (superseded its earlier mutable-binding inference section; not a technical blocker).

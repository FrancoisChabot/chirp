# Chirp Proposal Stack — Rollout Plan

This document tracks the adoption order, dependency structure, and readiness of the current proposal stack in `docs/proposals/`.

Two proposals serve as the stack's primary load-bearing hubs:

- [Unified Single-Nature Sequences](unified_sequences.md) is the root bottleneck (5 downstream proposals).
- [Explicit Positional Arguments](explicit_positional_arguments.md) builds on `_seq` / `_seq_of(_label)` and fans out to 7 downstream proposals.

## Dependency Overview

```mermaid
flowchart TD
    W0["Wave 0: Spec sync (trait / impl / T[N])"]

    US["unified_sequences"]
    DPSC["defer_public_set_comparisons"]
    MMBC["mandatory_mutable_binding_constraints"]
    LEL["literal_escapes_and_lexical"]
    UI["unreachable_intrinsic (deferred)"]

    EPA["explicit_positional_arguments"]
    DRP["dynamic_runtime_proofs"]
    DPV["dynamic_promise_validation"]

    MDM["modules_and_declaration_modifiers"]
    RCS["record_callable_shorthand"]
    VDTI["value_dispatched_trait_invocation"]

    DRC["dependent_result_constraints"]
    SRI["set_and_range_introspection"]
    EFL["enumerable_and_for_loops"]

    US --> EPA
    DPSC -. recommended .-> EPA
    US --> DRP
    DPSC --> DRP
    EPA --> DRP
    DRP --> DPV
    DPSC --> DPV

    MMBC --> MDM
    EPA --> MDM
    W0 -. spec sync .-> RCS
    EPA --> RCS
    W0 -. spec sync .-> VDTI
    EPA --> VDTI

    EPA --> DRC
    DRP --> DRC
    US --> SRI
    EPA --> SRI
    US --> EFL
    EPA --> EFL
    MDM --> EFL
```

Solid arrows denote hard upstream dependencies; dashed arrows denote recommended ordering or external spec-sync prerequisites. Optional soft links (such as `dependent_result_constraints` as an optional enabler for `value_dispatched_trait_invocation`, `set_and_range_introspection`, and `enumerable_and_for_loops`) are omitted for readability.

## Rollout Waves

### Wave 0 — Spec-Sync Housekeeping (Outside Proposals)

- Sync already-implemented `trait`, `impl T for N { ... }`, and `T[N]` syntax into [01_data_model.md](../spec/01_data_model.md#traits), [appendix_a_lexical.md](../spec/appendix_a_lexical.md), and [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf).
- Unblocks clean spec integration for [Callable-Slot Shorthand in Record Literals](record_callable_shorthand.md) and [Value-Dispatched Trait Invocation](value_dispatched_trait_invocation.md).

### Wave 1 — Independent Roots

All three proposals have no upstream dependencies and can be adopted in parallel:

1. **[Proposal to Defer Public Set Comparisons](defer_public_set_comparisons.md)** *(Ready)*
   - Removes public `⊆`, `⊂`, `_subseteq`, `_subset`, and `_coextensive` for v0.1 while retaining internal proof relations.
   - Recommended before Wave 2 to avoid migrating `_coextensive` only to remove it.
2. **[Proposal for Mandatory Mutable Binding Constraints](mandatory_mutable_binding_constraints.md)** *(Ready)*
   - Requires explicit `: C` on every `mut` binding (including destructuring items) and retires the `singleton-mut-constraint` warning pass and its test suite.
3. **[Proposal: Unified Single-Nature Sequences](unified_sequences.md)** *(Ready for core model)*
   - Replaces `_tuple(n)` and `_list` with `_seq`, `_seq_len`, `_seq_of(elem)`, indexed path updates `xs[i] = v`, and the internal `_seq` / `has [...]` / `_seq_of` proof floor.
   - Primary bottleneck; unblocks Wave 2 and four additional downstream proposals. Additional sequence helpers (append/concatenation, slicing, length-bounded constraints) remain deferred.

### Wave 2 — Central Callable Hub

4. **[Proposal for Explicit Positional Arguments](explicit_positional_arguments.md)** *(Ready; blocked on Wave 1)*
   - Replaces implicit leading-unnamed-argument inference with opt-in `pos` parameters, `_Callable.param_order`, multi-positional calls, and updated pipe/signature/bootstrap rules.
   - **Implementation note:** Consider unifying `(input_shape, param_order, result_constraint)` into a single *signature* component on internal *computations* during this wave to align with [Parameter-Dependent Result Constraints](dependent_result_constraints.md) and avoid refactoring `Computation` twice.
   - Unblocks Waves 3–5.

### Wave 3 — Dynamic Proofs & Checked Promises

5. **[Proposal: Dynamic Runtime Proofs](dynamic_runtime_proofs.md)** *(Ready; blocked on Waves 1–2)*
   - Establishes the internal proof floor for integer ranges/enumerated sets, `_seq` / `_seq_of`, and signature belonging (including extra defaulted parameters).
6. **[Proposal for Using Checked Promises in Dynamic Validation](dynamic_promise_validation.md)** *(Ready; blocked on `dynamic_runtime_proofs` + `defer_public_set_comparisons`)*
   - Allows a direct `_promise(v ∈ S)` call to establish a reusable runtime belonging fact within the same activation and registry state, enabling checked callback adapters.
   - Best adopted alongside `dynamic_runtime_proofs`.

### Wave 4 — Core Language Completion & Ergonomics

These proposals have a committed direction (or scoped v0.1 direction) and can be finalized and adopted independently once Wave 2 lands:

7. **[Proposal: Character and String Literal Escapes and Lexical Completion](literal_escapes_and_lexical.md)** *(v0.1 escape subset ready; independent)*
   - Adopt the v0.1 escape subset (`\n`, `\r`, `\t`, `\\`, `\'`, `\"`, `\0`, `\u{...}`) early to unblock real Chirp programs such as [examples/with_proposals/lexer.chirp](../../examples/with_proposals/lexer.chirp); keep multiline/raw strings, numeric bases, and Unicode normalization open.
8. **[Proposal: Module Model, `_import`, and Declaration Modifiers](modules_and_declaration_modifiers.md)** *(Direction set; 3 open questions)*
   - Finalize import key resolution, same-block shadowing, and partial side-effects on failed load; close the `let pub { mut x: int } = expr;` destructuring gap in [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf).
9. **[Proposal: Callable-Slot Shorthand in Record Literals](record_callable_shorthand.md)** *(Direction set; parser/formatting checks remaining)*
   - Confirm lookahead disambiguation for `{ f() => 1 }` / `{ f() { 1 }, }` vs. enumerated/predicate sets and canonical formatting.
10. **[Proposal: Value-Dispatched Trait Invocation](value_dispatched_trait_invocation.md)** *(Direction set; `_Callable` & Static Chirp open)*
    - Implement `T.op` opaque dispatchers integrating with `|>` and `pos` receivers; defer full `_Callable` / binary-trait Static Chirp rules if needed.

### Wave 5 — Advanced Constraints, Introspection & Iteration

11. **[Proposal: Parameter-Dependent Result Constraints](dependent_result_constraints.md)** *(Direction set; high complexity)*
    - Resolve `result_space(P)` bounding over non-singleton `P`, dependent signature-belonging proof floor, and Static Chirp verification.
12. **[Proposal: Range and Built-In Set Introspection](set_and_range_introspection.md)** *(Placeholder; needs design)*
    - Design a clean replacement for `_range_bounds` and `_is_struct_nature` to support `std/string` and `_seq` range slicing.
13. **[Proposal: Enumerable Protocol and `for` Loops](enumerable_and_for_loops.md)** *(Direction set; syntax & cursor details open)*
    - Finalize `in` vs. `∈` rules, `_enumerated_set` / composed-set iteration order, and `_Cursor` / `_is_finite` details.

### Deferred (Post-v0.1 / Optional)

14. **[Proposal: Unreachable / Assumption Intrinsic (`_unreachable`)](unreachable_intrinsic.md)** *(Placeholder; no dependents)*
    - Evaluate only if concrete Static Chirp / FFI / compiled-runtime patterns demonstrate a need beyond `_promise(...)` and `_panic(...)`.

## Quick-Reference Index

| Wave | Proposal | Readiness | Hard Upstream Dependencies |
| :---: | :--- | :--- | :--- |
| 1 | [defer_public_set_comparisons.md](defer_public_set_comparisons.md) | Ready | None |
| 1 | [mandatory_mutable_binding_constraints.md](mandatory_mutable_binding_constraints.md) | Ready | None |
| 1 | [unified_sequences.md](unified_sequences.md) | Ready (core model) | None |
| 2 | [explicit_positional_arguments.md](explicit_positional_arguments.md) | Ready | `unified_sequences` |
| 3 | [dynamic_runtime_proofs.md](dynamic_runtime_proofs.md) | Ready | `unified_sequences`, `defer_public_set_comparisons`, `explicit_positional_arguments` |
| 3 | [dynamic_promise_validation.md](dynamic_promise_validation.md) | Ready | `dynamic_runtime_proofs`, `defer_public_set_comparisons` |
| 4 | [literal_escapes_and_lexical.md](literal_escapes_and_lexical.md) | v0.1 escapes ready | None |
| 4 | [modules_and_declaration_modifiers.md](modules_and_declaration_modifiers.md) | Direction set | `mandatory_mutable_binding_constraints`, `explicit_positional_arguments` |
| 4 | [record_callable_shorthand.md](record_callable_shorthand.md) | Direction set | `explicit_positional_arguments` |
| 4 | [value_dispatched_trait_invocation.md](value_dispatched_trait_invocation.md) | Direction set | `explicit_positional_arguments` |
| 5 | [dependent_result_constraints.md](dependent_result_constraints.md) | Direction set | `explicit_positional_arguments`, `dynamic_runtime_proofs` |
| 5 | [set_and_range_introspection.md](set_and_range_introspection.md) | Placeholder | `unified_sequences`, `explicit_positional_arguments` |
| 5 | [enumerable_and_for_loops.md](enumerable_and_for_loops.md) | Direction set | `unified_sequences`, `explicit_positional_arguments`, `modules_and_declaration_modifiers` |
| Deferred | [unreachable_intrinsic.md](unreachable_intrinsic.md) | Placeholder | None |

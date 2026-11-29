# Chirp Proposal Stack — Rollout Plan

This document tracks the adoption order, dependency structure, and readiness of the current proposal stack in `docs/proposals/`.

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

### Wave 0 — Spec-Sync Housekeeping (Outside Proposals) — **Done**

- Synced already-implemented `trait`, `impl T for N { ... }`, and `T[N]` syntax into [01_data_model.md](../spec/01_data_model.md#traits), [appendix_a_lexical.md](../spec/appendix_a_lexical.md), [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf), and [quick_intro.md](../guide/quick_intro.md).

### Wave 1 — Independent Roots — **Done**

1. ~~**Proposal to Defer Public Set Comparisons**~~ *(Done & removed)*
2. ~~**Proposal for Mandatory Mutable Binding Constraints**~~ *(Done & removed)*
3. ~~**Proposal: Unified Single-Nature Sequences**~~ *(Done & removed)*

### Wave 2 — Central Callable Hub — **Done**

4. ~~**Proposal for Explicit Positional Arguments**~~ *(Done & removed)*

### Wave 3 — Dynamic Proofs & Checked Promises — Done

5. [Minimum Dynamic proofs](../spec/02_exec_model.md#minimum-dynamic-proofs)
6. [Checked promises](../spec/02_exec_model.md#checked-promises)

### Waves 4 and 5 — Specified for review

The following drafts propose v0.1 rules. Adoption requires reconciling the affected chapters, bootstrap, grammar and conformance cases. Existing normative chapters continue to describe the adopted language.

| Wave | Proposal | Decision to review |
| --- | --- | --- |
| 4 | [Lexical rules](literal_escapes_and_lexical.md) | Pin identifier tables and separators. Keep decimal integers and single-line escaped literals. |
| 4 | [Modules and declaration modifiers](modules_and_declaration_modifiers.md) | Specify path identity, exports, shadowing, failed initialization and registry authority. |
| 4 | [Callable entries in record literals](../spec/03_core_language.md#callable-entries-in-record-literals) | Adopted. |
| 4 | [Value-dispatched trait invocation](value_dispatched_trait_invocation.md) | Dispatch on the first positional value. Use a lambda when a callback requires a signature. |
| 5 | [Dependent result constraints](dependent_result_constraints.md) | Preserve input/result correlation across defaults, recursive calls and changes to the registry. |
| 5 | [Range and nature inspection](set_and_range_introspection.md) | Expose optional endpoint records and a nature-category query. |
| 5 | [Enumeration and for loops](enumerable_and_for_loops.md) | Use immutable cursors, a uniform collection loop, a checked set loop and a separate finiteness certificate. |

### Deferred beyond v0.1

The [unreachability proposal](unreachable_intrinsic.md) specifies the v0.1 disposition and the condition for reconsidering an unchecked intrinsic.

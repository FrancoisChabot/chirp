STATUS: Draft

# Proposal: Module Model, `_import`, and Declaration Modifiers

> [!Note]
> This draft establishes the proposed direction for module values, declaration modifiers, and cross-module trait authority. The remaining open questions are listed below.

## Problem

Several foundational sections of [03_core_language.md](../spec/03_core_language.md) and [04_bootstrapped_environment.md](../spec/04_bootstrapped_environment.md) remain outlines/placeholders:

- [Declarations and scope](../spec/03_core_language.md#declarations-and-scope) does not yet normatively specify block/module lexical scoping, shadowing, `mut`, `pub`, or `final` (unshadowable *bindings*).
- [Modules and the initial environment](../spec/03_core_language.md#modules-and-the-initial-environment) does not specify how modules are resolved, loaded, cached, or represented as *values* by `_import`.
- In particular, it is unspecified what *nature* an imported module *value* has (an ordinary *record*, a *struct-value*, or a dedicated opaque module *nature*), which determines how destructuring (`let { Iter, begin } = _import("std/string");`), `shape` checks, and `==` behave on modules.

## Goals

- Specify normative lexical scope, shadowing, and lifetime rules for `let` declarations and the `mut`, `pub`, and `final` modifiers. Under [Mandatory Mutable Binding Constraints](mandatory_mutable_binding_constraints.md), every `mut` binding requires an explicit `: C` constraint.
- Specify `_import` evaluation, module path/format resolution, module caching/deduplication, cyclic import handling, and the *nature* and *sameness* of imported module *values*.
- Clarify the boundary between normal modules and privileged bootstrap modules (`__chirp_boot`, `_`-prefixed identifiers).
- Specify which modules can register implementations in the shared *trait registry*.

## Proposed direction

### Module values, caching, and modifiers

- **Plain `_record` module values:** `_import` yields a plain `_record` mapping each `pub` binding identifier of the imported module to its *value*. Destructuring (`let { Iter, begin } = _import("std/string");`), structural *shape* constraints (`has { ... }`), and *sameness* (`==`) work directly without introducing a dedicated module *nature*.
- **No `pub mut` (including destructuring):** `pub mut` is an **error**, including combining `pub` with per-item `mut` in a destructuring declaration (`let pub { mut x: int } = expr;`, closing the current `<destructure-modifiers>` + `<item-mut>` gap in [Appendix B](../spec/appendix_b_grammar.bnf)). This keeps module exports strictly value-oriented (consistent with capture-by-value). Private top-level `mut` *bindings* remain permitted within a module for initialization and staging.
- **Once-per-environment caching and cycles:** Each canonical module is evaluated at most once per execution environment and its resulting `_record` is cached; subsequent imports return the cached `_record` with no *side-effect*. Failed module evaluation is not cached. Cyclic `_import` dependencies are an **error**.
- **`final` as lexical unshadowability:** `final` prevents shadowing the binding in its declaring scope and all nested scopes within the module (and globally for privileged bootstrap `pub final` *bindings* such as `true`, `false`, and `int`). Because normal `_import` yields a `_record` of *values*, `final` does not impose shadowing restrictions on importers.

### Trait registration, exclusion, and sealing across modules

- **Origin module attribution (committed direction):** Every *origin* (syntactic definition site or `_mint_origin()` call) records the module in which it was created; privileged bootstrap modules own all built-in *traits* and *natures*.
- **Orphan rule for `_implement`, `impl`, and `_exclude`:** A module MAY register an *implementation* (`_implement` / `impl`) or an [exclusion](../spec/02_exec_model.md#exclusion) (`_exclude`) for a `(trait, nature)` pair if the *trait* or the *nature* originates in that module. Acting on a pair for which both originate elsewhere is an **error**.
  - Determine the acting module from the lexical site that calls `_implement` / `_exclude` or evaluates `impl`. An exported staging helper uses the module in which its registration code is defined. For a *trait* or *nature* produced by a parameterized factory, use the module of its defining *origin*. Imports, re-exports, and calls to the factory from another module leave that *origin* unchanged.
  - The [registry's conflict rule](../spec/02_exec_model.md#registration) applies even when both modules have authority or belong to the same project: the first successful registration fixes the *implementation*, re-registering the *same* *implementation* is a no-op, and registering a different *implementation* is an **error**.
- **Authority for `_seal_trait`:** Because sealing a *trait* `T` closes it globally across all *natures*, `_seal_trait(T)` is permitted only in the module that owns `T` or in the top-level entry/staging module.

## Open questions

- **Import key resolution:** Specify exact lookup order and normalization for relative vs. standard-library (`std/...`) import keys and search paths.
- **Same-block shadowing:** Confirm whether a non-`final` `let` in the same block may shadow an earlier local `let` or parameter binding, or whether shadowing is restricted to nested blocks.
- **Partial side-effects on failed module load:** Confirm whether a failed module evaluation leaves earlier staging registrations in place (typical in Dynamic Chirp, which traps) or requires transactional rollback.

## Dependencies

- **Upstream:**
  - [Mandatory Mutable Binding Constraints](mandatory_mutable_binding_constraints.md) — requires an explicit `: C` constraint on every `mut` binding in `let` and destructuring declarations.
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — `_import` follows the `pos key` / named `format` convention established there.
- **Downstream:**
  - [Enumerable Protocol and `for` Loops](enumerable_and_for_loops.md) — relies on lexical scoping and shadowing rules for `for` loop bindings.

STATUS: Draft

# Proposal: Module Model, `_import`, and Declaration Modifiers

> [!Note]
> This is a placeholder proposal recording an open specification gap. The module representation and scoping rules remain open.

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

## Trait registration across modules

A module MAY register an implementation for a `(trait, nature)` pair if the trait or the nature originates in that module. Registering a pair for which both originate elsewhere is an **error**. This rule applies to both `_implement` and `impl` blocks.

Determine the registering module from the lexical site that calls `_implement` or evaluates `impl`. An exported staging helper uses the module in which its registration code is defined. For a trait or nature produced by a parameterized factory, use the module of its defining origin. Imports, re-exports, and calls to the factory from another module leave that origin unchanged.

The [registry's conflict rule](../spec/02_exec_model.md#registration) applies even when both modules have authority or belong to the same project. The first successful registration fixes the implementation for the pair. Registering the same implementation again is a no-op. Registering a different implementation is an **error**. These rules also apply if cyclic imports are permitted.

Decide the treatment of privileged bootstrap registration and the authority for `_seal_trait` and [`_exclude`](../spec/02_exec_model.md#exclusion) when specifying those operations' module boundaries.

## Open questions

- **Module value *nature*:** Does `_import("...")` yield a plain *record* of `pub` *bindings*, a *struct-value* of a per-module *struct-definition*, or a dedicated built-in module *nature* (supporting `.` member lookup and optionally `_Set` / `shape` compatibility)?
- **Repeated imports and side-effects:** Is each module evaluated at most once per execution environment and cached, and does importing an already-loaded module produce no *side-effect*? What happens if module evaluation fails partway through or mutates the *trait registry*?
- **Cycles:** Are cyclic `_import` dependencies always an **error**, and how are relative vs. standard-library (`std/...`) import keys resolved?
- **`final` and shadowing semantics:** Does `final` prevent shadowing only in the same scope, in all nested scopes within the module, or across imports? Can a local `let` shadow an outer `let` in the same block or a parameter binding?
- **Top-level `mut`:** Are top-level `mut` *bindings* permitted in modules, and if so, can `pub mut` be exported (and how does that interact with capture-by-value and module values)?

## Dependencies

- **Upstream:**
  - [Mandatory Mutable Binding Constraints](mandatory_mutable_binding_constraints.md) — requires an explicit `: C` constraint on every `mut` binding in `let` and destructuring declarations.
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — `_import` follows the `pos key` / named `format` convention established there.
- **Downstream:**
  - [Enumerable Protocol and `for` Loops](enumerable_and_for_loops.md) — relies on lexical scoping and shadowing rules for `for` loop bindings.

STATUS: Draft

# Proposal: Value-Dispatched Trait Invocation

> [!Note]
> This is a placeholder proposal recording an open design area deferred from [Trait Definition, Implementation Syntax, and Implementation Lookup](../spec/01_data_model.md#traits).

## Problem

Under [trait_syntax_and_lookup.md](../spec/01_data_model.md#traits), `T[N]` looks up the *implementation* *struct-value* for a *trait* `T` and *nature* `N`. That works concisely when `N` is already in scope (`let { le } = _Orderable[T];`). However, when a caller only holds a *value* `x` constrained to a *trait* (such as `x: _Display`), invoking an operation requires writing `_Display[_nature_of(x)].fmt(x)`—repeating `x` and naming `_nature_of`.

## Goals

- Provide ergonomic syntax for invoking or projecting a *trait* operation from a *value* by dispatching on `_nature_of(x)`.
- Preserve the strict separation between a *nature* *value* `N` (whose own *nature* is `_nature`) and a *value* of *nature* `N`.
- Avoid polluting `.` member lookup or introducing implicit traits-in-scope magic.

## Open questions

- **Dispatch syntax:** Should value-dispatched invocation use a dedicated trait-qualified projection/call operator, integrate with `|>` ([Pipe operator](../spec/03_core_language.md#pipe-operator)), or introduce a first-class syntax for extracting an *implementation* from a *value*'s *nature*?
- **Multi-argument and binary traits:** How should value-dispatched syntax handle operations that take multiple *values* of the same *nature* (such as `_Orderable.le(left=a, right=b)` when `a ∈ _Orderable`, `b ∈ _Orderable`, and `_nature_of(a) == _nature_of(b)`)?
- **Static analysis:** How does value-dispatched invocation interact with *constraint* refinement and *trait* sealing in [05_static_analysis.md](../spec/05_static_analysis.md)?

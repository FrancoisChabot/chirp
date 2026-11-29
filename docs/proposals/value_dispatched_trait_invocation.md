STATUS: Draft

# Proposal: Value-Dispatched Trait Invocation

> [!Note]
> This is a placeholder proposal recording an open design area deferred from trait/implementation syntax (`trait`, `impl T for N { ... }`, and `T[N]`, implemented in the interpreter and pending spec sync into [Traits](../spec/01_data_model.md#traits)).

## Problem

With trait lookup `T[N]`, indexing a *trait* `T` by a *nature* `N` yields the *implementation* *struct-value*. That works concisely when `N` is already in scope (`let { le } = _Orderable[T];`). However, when a caller only holds a *value* `x` constrained to a *trait* (such as `x: _Display`), invoking an operation requires writing `_Display[_nature_of(x)].fmt(self=x)` (or `.fmt(x)` if `fmt` marks its receiver `pos`)—repeating `x` and naming `_nature_of`.

## Goals

- Provide ergonomic syntax for invoking or projecting a *trait* operation from a *value* by dispatching on `_nature_of(x)`.
- Preserve the strict separation between a *nature* *value* `N` (whose own *nature* is `_nature`) and a *value* of *nature* `N`.
- Avoid polluting `.` member lookup or introducing implicit traits-in-scope magic.

## Proposed direction

- **Positional receivers (`pos`):** Reframe trait receivers around explicit `pos` parameters rather than a magic `self` parameter name. Standard trait protocols mark their receiver `pos` under [Explicit Positional Arguments](explicit_positional_arguments.md) (`pos self`, or `pos left, pos right` for `_Orderable.le`). Value-dispatched invocation resolves `T[_nature_of(x)].op` and supplies `x` as the leading unnamed (`pos`) argument—using the exact same placement rule as `|>` while keeping named calls (`self=x`, `left=a, right=b`) valid.

## Open questions

- **Dispatch syntax:** Should value-dispatched invocation integrate directly with `|>` (e.g., `x |> _Display.fmt`, `a |> _Orderable.le(b)`), use a dedicated trait-qualified call/projection operator, or both?
- **Multi-argument and binary traits:** How should value-dispatched syntax check or constrain operations that take multiple *values* of the same *nature* (such as `a |> _Orderable.le(b)` when `a ∈ _Orderable`, `b ∈ _Orderable`, and `_nature_of(a) == _nature_of(b)`)?
- **Static analysis:** How does value-dispatched invocation interact with *constraint* refinement and *trait* sealing in [05_static_analysis.md](../spec/05_static_analysis.md)?

## Dependencies

- **Upstream:**
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — receiver-first dispatch and `|>` pipe integration depend on how `pos` and `|>` place unnamed arguments and whether trait methods mark receivers `pos`.
  - [Parameter-Dependent Result Constraints](dependent_result_constraints.md) — optional enabler for tight Static Chirp return constraints when dispatching trait methods returning `Self` on trait-constrained values.
- **Downstream:** None.

STATUS: Draft

# Proposal: Value-Dispatched Trait Invocation

> [!Note]
> This draft establishes the proposed `T.op` opaque-dispatcher direction, deferred from trait/implementation syntax (`trait`, `impl T for N { ... }`, and `T[N]`, implemented in the interpreter and pending spec sync into [Traits](../spec/01_data_model.md#traits)). The remaining `_Callable` and Static Chirp open questions are listed below.

## Problem

With trait lookup `T[N]`, indexing a *trait* `T` by a *nature* `N` yields the *implementation* *struct-value*. That works concisely when `N` is already in scope (`let { le } = _Orderable[T];`). However, when a caller only holds a *value* `x` constrained to a *trait* (such as `x: _Display`), invoking an operation requires writing `_Display[_nature_of(x)].fmt(self=x)` (or `.fmt(x)` if `fmt` marks its receiver `pos`)—repeating `x` and naming `_nature_of`.

## Goals

- Provide ergonomic syntax for invoking or projecting a *trait* operation from a *value* by dispatching on `_nature_of(x)`.
- Preserve the strict separation between a *nature* *value* `N` (whose own *nature* is `_nature`) and a *value* of *nature* `N`.
- Avoid polluting `.` member lookup or introducing implicit traits-in-scope magic.

## Proposed direction

- **First-class opaque dispatcher (`T.op`):** Projecting `.op` on a *trait* *value* `T` yields a first-class *value* of an opaque built-in *nature* (with *sameness* determined by `(trait, label)`). Because `T.op` is a normal first-class *value*, it integrates with `|>` (`x |> _Display.fmt`, `a |> _Orderable.le(b)`, `a |> _Add.add(b)`) with zero special pipe syntax and can be bound or passed to higher-order functions.
- **Leading-argument dispatch:** Calling `T.op(arg0, ...)` (directly or via `|>`) evaluates arguments in source order, dispatches on the leading positional argument's *nature* `N = _nature_of(arg0)` first to resolve `T[N].op`, and delegates argument placement, validation, and *invocation* to `T[N].op` with `arg0` as the leading unnamed (`pos`) argument.
- **Positional receivers (`pos`):** Trait receivers use explicit `pos` parameters rather than a magic `self` identifier. Standard trait protocols mark their receiver (and primary binary/index operand) `pos` under [Explicit Positional Arguments](explicit_positional_arguments.md) (`pos self` for unary protocols, `pos left, pos right` for `_Orderable.le`, `pos self, pos rhs` for `_Add`..`_Rem`, and `pos self, pos index` for `_Indexable`), while keeping named calls (`self=x`, `left=a, right=b`, etc.) valid.

## Open questions

- **`_Callable` and *signature* belonging for `T.op`:** While `T.op` can start as an opaque built-in dispatcher that requires a leading positional argument, decide later whether/how `T.op` implements `_Callable` (exposing a unified `param_space`, `param_order`, and *signature* belonging across implementing *natures*) and whether named-only calls like `_Display.fmt(self=x)` should be supported.
- **Multi-argument and binary traits:** How should Static Chirp check or constrain operations that take multiple *values* of the same *nature* (such as `a |> _Orderable.le(b)` when `a ∈ _Orderable`, `b ∈ _Orderable`, and `_nature_of(a) == _nature_of(b)`)?
- **Static analysis:** How does value-dispatched invocation interact with *constraint* refinement and *trait* sealing in [05_static_analysis.md](../spec/05_static_analysis.md)?

## Dependencies

- **Upstream:**
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — receiver-first dispatch and `|>` pipe integration depend on how `pos` and `|>` place unnamed arguments and whether trait methods mark receivers `pos`.
  - [Parameter-Dependent Result Constraints](dependent_result_constraints.md) — optional enabler for tight Static Chirp return constraints when dispatching trait methods returning `Self` on trait-constrained values.
- **Downstream:** None.

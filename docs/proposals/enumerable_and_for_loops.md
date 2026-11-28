STATUS: Draft

# Proposal: Enumerable Protocol and `for` Loops

> [!Note]
> This is a placeholder proposal recording an open specification gap. The mechanism and interface details remain open.

## Problem

[quick_intro.md](../guide/quick_intro.md#for-loops) describes `for (x ∈ source)` as dispatching through an `_Enumerable` *trait* and cooperating with `_Orderable`, and [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) exposes `_is_enumerable` and `_is_finite` alongside [04_bootstrapped_environment.md](../spec/04_bootstrapped_environment.md#enumeration-order-and-comparison). However:

- Neither [01_data_model.md](../spec/01_data_model.md) nor [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) defines an `_Enumerable` *trait* or its operations.
- [Conditional evaluation and iteration](../spec/03_core_language.md#conditional-evaluation-and-iteration) leaves `for` loops as a placeholder, with no normative rule for evaluating the source expression, binding the loop variable, handling `break` / `continue`, or iterating non-set *values* vs. *sets*.
- There is no specified protocol allowing user-defined *natures* or user-defined `_Set` *implementations* to participate in `for` iteration, nor a specification of how `_Orderable` affects iteration order when the source is infinite (such as `int`) or has no minimum *value*.

## Goals

- Define `_Enumerable` as a standard *trait* (alongside `_Set`, `_Orderable`, `_Dereferenceable`, and `_Indexable`), specifying its required operations, *purity* / *value-range* requirements, and **obligations**.
- Specify the exact relationship between `_Enumerable`, `_is_enumerable`, `_is_finite`, and built-in *sets* (such as *enumerated sets*, *range sets*, *natures*, and *composed sets*).
- Specify normative runtime and *constraint* behavior for `for (x ∈ expr) body`, including the *constraint* of the loop variable `x`, scoping, `break` / `continue`, and [registry stability](../spec/02_exec_model.md#registry-stability-of-constraints) when iterating while the *trait registry* is open.

## Open questions

- **Trait interface shape:** Should `_Enumerable` expose a cursor/iterator protocol (such as `iter(self)` yielding a `_Dereferenceable` step, or `start` / `next` / `current`), a generator/fold callback, or both?
- **Sets vs. non-set collections:** Does `for (x ∈ s)` require `s ∈ _Enumerable` (with built-in *set* *natures* implementing `_Enumerable`), or can any *set* whose elements are known enumerable be iterated? How do *composed sets* (e.g. `A ∪ B`, `(0..10) ∩ P`) inherit enumerability?
- **Ordering guarantee:** When a *set* contains *values* of an `_Orderable` *nature*, under what exact conditions is ascending order mandatory vs. best-effort (for example, `int` vs. `1..=10` vs. `{3, 1, 2}` vs. heterogeneous `{1, "a"}`)?
- **Loop variable *constraint*:** Is the loop variable `x` bound with *constraint* `source` when `source` is a *set*, or something derived from `_Enumerable` when `source` is a non-set collection? What happens if `source` is a user-defined *set* whose `belongs` diverges on some candidates?

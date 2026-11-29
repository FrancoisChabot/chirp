STATUS: Draft

# Proposal: Enumerable Protocol and `for` Loops

> [!Note]
> This draft establishes the proposed direction for nature-level `_Enumerable`, cursor iteration, and `for` loops. The remaining syntax, ordering, and cursor open questions are listed below.

## Problem

[quick_intro.md](../guide/quick_intro.md#for-loops) describes `for (x ∈ source)` as dispatching through an `_Enumerable` *trait* and cooperating with `_Orderable`, and [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) exposes `_is_enumerable` and `_is_finite` alongside [04_bootstrapped_environment.md](../spec/04_bootstrapped_environment.md#enumeration-order-and-comparison). However:

- Neither [01_data_model.md](../spec/01_data_model.md) nor [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) defines an `_Enumerable` *trait* or its operations.
- [Conditional evaluation and iteration](../spec/03_core_language.md#conditional-evaluation-and-iteration) leaves `for` loops as a placeholder, with no normative rule for evaluating the source expression, binding the loop variable, handling `break` / `continue`, or iterating non-set *values* vs. *sets*.
- There is no specified protocol allowing user-defined *natures* or user-defined `_Set` *implementations* to participate in `for` iteration, nor a specification of how `_Orderable` affects iteration order when the source is infinite (such as `int`) or has no minimum *value*.

## Goals

- Define `_Enumerable` as a standard *trait* (alongside `_Set`, `_Orderable`, `_Dereferenceable`, and `_Indexable`), specifying its required operations, *purity* / *value-range* requirements, and **obligations**.
- Specify the exact relationship between `_Enumerable`, `_is_enumerable`, `_is_finite`, and built-in *sets* (such as *enumerated sets*, *range sets*, *natures*, and *composed sets*).
- Specify normative runtime and *constraint* behavior for `for (x ∈ expr) body`, including the *constraint* of the loop variable `x`, scoping, `break` / `continue`, and [registry stability](../spec/02_exec_model.md#registry-stability-of-constraints) when iterating while the *trait registry* is open.

## Proposed direction

- **Nature-level `_Enumerable` with `can_enumerate` (matching `_Dereferenceable` and `_Indexable`):** Keep *traits* strictly nature-level ([01_data_model.md](../spec/01_data_model.md#traits)) so `v ∈ T` remains total, terminating, and monotonic. Any *nature* whose *values* may be enumerable (`_range`, `_enumerated_set`, `_composed_set`, `_nature`, `_seq`, `string`, user collections) implements `_Enumerable` with:
  - `can_enumerate(pos self: Self) -> bool`: a *pure* *predicate* (respecting *sameness*) indicating whether this specific *value* can be enumerated (e.g., `true` for `0..10`, `false` for `<=10` or unenumerable *composed sets*/*ranges*).
  - `start(pos self: Self)`: a *pure* *value producer* (required when `can_enumerate(self)` is `true`) yielding an initial cursor whose *nature* implements `_Dereferenceable` and a cursor-advance *trait* (`_Cursor`, providing `next(pos self: Self) -> Self` when `can_deref(self)` is `true`, matching [std/string.chirp](../../lib/chirp/std/string.chirp)'s `Iter`).
  - Value-level enumerability is then a *set* built on top of the *trait* (`_is_enumerable(v)` checks `v ∈ _Enumerable && _Enumerable[_nature_of(v)].can_enumerate(v)`), with the same positive-presence [registry stability](../spec/02_exec_model.md#registry-stability-of-dereference-sets) behavior as `@S` (no need to seal `_Enumerable`).
- **Loop syntax (`in` vs. `∈`):** Introduce the reserved keyword `in` for iterating ordered / non-set `_Enumerable` collections (`for (x in xs)` on `_seq`, `string`, user collections), keeping `∈` strictly for `_Set` belonging (`for (x ∈ S)` requires `S ∈ _Set`). Update [Appendix A](../spec/appendix_a_lexical.md) and [Appendix B](../spec/appendix_b_grammar.bnf) accordingly.
- **Loop desugaring and *constraint* derivation:** `for (x in source) { body }` (and `for (x ∈ S) { body }`, which additionally requires `S ∈ _Set`) requires the source to satisfy `can_enumerate`, starts a cursor `cur`, and loops while `cur ∈ @_any`, binding `x = *cur` and advancing via `cur = _Cursor[_nature_of(cur)].next(cur)` (or `cur = _Cursor.next(cur)` if [Value-Dispatched Trait Invocation](value_dispatched_trait_invocation.md) is adopted).
  - Because `deref` is a *callable*, its `result_space` over `@_any` supplies `x`'s *constraint* without requiring [Parameter-Dependent Result Constraints](dependent_result_constraints.md). For `_Set` *natures* implementing `_Enumerable`, an **obligation** that every yielded `*cur` *belongs* to `source` allows tightening `x`'s *constraint* to `source`.
- **No global `_Orderable` magic in `for`:** Each implementing *nature*'s `_Enumerable` implementation defines its own iteration order (e.g., index order for `_seq` and `string`, ascending step order for ranges) rather than baking a global "`_Orderable` if possible" rule into `for` itself.

## Open questions

- **`in` on `_Set` sources:** Confirm whether `for (x in S)` also accepts `_Enumerable` `_Set` values (as the uniform iteration form) while `for (x ∈ S)` specifically asserts `S ∈ _Set`, or whether `in` and `∈` partition non-set vs. set sources.
- **Enumerated-set and composed-set order:** For `_enumerated_set` (e.g. `{3, 1, 2}`) and *composed sets* (e.g. `A ∪ B`, `(0..10) ∩ P`), should iteration order be unspecified (with an explicit `sorted(s)` helper when `_Orderable` order is desired), or should homogeneous `_Orderable` enumerated sets sort within `_enumerated_set`'s own `_Enumerable` implementation?
- **Cursor trait naming and finiteness:** Confirm the exact name and operations of `_Cursor` (e.g., `next` returning a new cursor vs. combined step) and how `_is_finite` connects to `_Enumerable` (e.g., whether finiteness is a separate predicate on `_Enumerable` or an independent query).

## Dependencies

- **Upstream:**
  - [Unified Single-Nature Sequences](unified_sequences.md) — supplies the `_seq` nature that `_Enumerable` will provide a built-in implementation for.
  - [Module Model, `_import`, and Declaration Modifiers](modules_and_declaration_modifiers.md) — defines lexical scoping and shadowing rules needed for the loop variable `x` in `for (x ∈ expr) body`.
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — establishes `pos` vs. named-only conventions for `_Enumerable` trait methods and `_is_enumerable`/`_is_finite`.
  - [Range and Built-In Set Introspection](set_and_range_introspection.md) — optional coordination for iterating ranges and built-in sets cleanly without ad-hoc intrinsics.
  - [Parameter-Dependent Result Constraints](dependent_result_constraints.md) — optional enabler for expressing element/iterator return constraints in `_Enumerable` helpers.
- **Downstream:** None.

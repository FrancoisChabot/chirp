STATUS: Draft

# Proposal: Unified Single-Nature Sequences

> [!Note]
> This draft establishes the core single-nature sequence model (`_seq` and `_seq_of`) needed by downstream proposals such as [Explicit Positional Arguments](explicit_positional_arguments.md). Surface update ergonomics and standard-library helpers remain open.

## Problem

Chirp currently splits finite ordered sequences across two separate mechanisms that carry the exact same underlying payload:

- **Fixed-arity tuples** (`[a, b]`, constrained by `has [A, B]`) assign a distinct built-in *nature* `_tuple(n)` per length `n`. Because `_tuple(n)` is an infinite family of *natures*, users cannot implement a *trait* for all tuples, `_natures_in_set` over a variable-length tuple set must over-approximate to `_nature`, and constraining a variable-length sequence of values (such as a callable's positional parameter order `[.a, .b]`) requires a special-purpose workaround.
- **Variable-length lists** ([00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) and [04_bootstrapped_environment.md](../spec/04_bootstrapped_environment.md#dereference-indexing-and-standard-string-iterators)) reference an undocumented `_list` *nature* (`natures.list`) with its own duplicate `_Indexable` *implementation*, no literal syntax, and no specification in [01_data_model.md](../spec/01_data_model.md) or [03_core_language.md](../spec/03_core_language.md).

This split works against Chirp's separation of *nature* and *constraint*. Just as `int` is one *nature* regardless of bit width and `string` is one *nature* regardless of length, fixed-arity heterogeneous tuples and variable-length homogeneous lists are simply different *constraints* over the same sequence *values*.

## Core data model

### The unified sequence nature (`_seq`)

Retire both the per-arity `_tuple(n)` *nature* family and the separate undocumented `_list` *nature*. Replace them with a single built-in *nature* `_seq`:

- Every sequence literal `[v0, …, v_{n-1}]` (including `[]`) is a *value* of *nature* `_seq`.
- **Sameness:** Two `_seq` *values* are the *same* if and only if they have the same length and their elements at each index are pairwise the *same*.
- **Length (`_seq_len`):** Expose a built-in *pure* *value producer* `_seq_len(s: _seq): int` in bootstrap (with result in `>=0`, marking `s` as `pos` once [Explicit Positional Arguments](explicit_positional_arguments.md) is adopted) returning the number of elements in `s`.
- **Indexing:** `_seq` has a single built-in `_Indexable` *implementation* (replacing both tuple and list indexing implementations) where `can_index(self, index)` holds if and only if `index ∈ int && 0 <= index && index < _seq_len(self)`. Consequently, negative or out-of-bounds indices yield `false` from `can_index` and raise an **error** on `seq[i]` under [Evaluating dereference and indexing](../spec/02_exec_model.md#evaluating-dereference-and-indexing).
- **Indexed path updates (`xs[i] = v`):** [Path assignment](../spec/02_exec_model.md#path-assignment-and-compound-assignment) extends to allow `[idx]` path segments on `_seq` *values* rooted at a `mut` *binding*: validate `can_index`, reconstruct a new `_seq` with element `idx` replaced bottom-up, and re-validate the root *binding*'s *constraint* (preserving value-oriented mutation with no aliasing).
- **Bootstrap migration:** Migrate `_mint_finite`'s result struct from `values: _list` to `values: _seq` (optionally with invariant `| values ∈ _seq_of(nature)`).
- **Fixed-arity positional constraints (`has [...]`):** `has [C0, …, C_{k-1}]` tests that a *value* has *nature* `_seq`, has length `k`, and satisfies `v[i] ∈ Ci` left-to-right.
- **Compiled representation:** Because Static Chirp selects layout from *constraints* rather than *natures*, a binding constrained to `has [int, string]` can compile to a flat unboxed 2-field struct without a runtime length field, `has [u8, u8, u8, u8]` to a fixed array, a bounded-length sequence (e.g. length `3..=4`) to an inline small-array, and an unbounded `_seq_of(u8)` to a dynamic array or slice.

### Homogeneous sequence sets (`_seq_of`)

Introduce a built-in *pure* *value producer* `_seq_of(elem: _Set)` in bootstrap (marking `elem` as `pos` once [Explicit Positional Arguments](explicit_positional_arguments.md) is adopted):

- `elem` MUST be a *set*. `_seq_of(elem)` yields a *set* of a dedicated built-in *nature* implementing `_Set`.
- **Belonging:** A *value* `v` *belongs* to `_seq_of(C)` if and only if `v ∈ _seq` and every element `v[0], …, v[n-1]` *belongs* to `C`. Testing checks elements left-to-right and short-circuits on `false` (so `[] ∈ _seq_of(C)` is `true` for every *set* `C`, including `{}`).
- **Belonging ranges and introspection:** `belongs_range` yields `{false}` for non-`_seq` *natures* and evaluates elementwise on `has [C0, …, Ck]` (yielding `{false}` if any element range is `{false}`, `{true}` if all are `{true}`, and `{true, false}` otherwise). `_natures_in_set(_seq_of(C))` always yields `{_seq}`. `_seq_of({})` is *coextensive* with `{[]}` (finite and enumerable); `_seq_of(_any)` is *coextensive* with `_seq`; for non-empty `C`, `_seq_of(C)` is infinite.
- **Sameness:** `_seq_of(A) == _seq_of(B)` if and only if `A == B`, independent of the *trait registry*.
- **Internal proof floor:** `has [C0, …, Ck] ⊆ _seq_of(D)` whenever every `Ci ⊆ D` (and `has [] ⊆ _seq_of(D)` unconditionally), `_seq ⊆ _seq_of(D)` whenever `_any ⊆ D`, and `_seq_of(A) ⊆ _seq_of(B)` whenever `A ⊆ B`.

## Open questions

- **Additional sequence operations:** Beyond `_seq_len` and `_Indexable`, what additional bootstrap primitives on `_seq` (e.g., append/concatenation, slicing) versus standard-library helpers (`std/seq` / `std/vec`) are needed, and how does sequence slicing share the range introspection model with `std/string`'s `slice_range`?
- **Future length constraints:** For now, `_seq_of(elem)` takes only the element *constraint* and length bounds use predicate sets (`{ s: _seq_of(int) | _seq_len(s) ∈ 3..=4 }`). Whether length-bounded sequence constraints should later gain a dedicated constructor or surface syntax remains deferred.
- **Future extensible indexed updates:** For now, indexed path updates (`xs[i] = v`) apply strictly to `_seq` (leaving `_Indexable` untouched). Whether user-defined *natures* should later opt into indexed path updates via a trait, and what ergonomic helpers (`push` / `pop` / concatenation) should live in `std`, remain deferred.

## Dependencies

- **Upstream:** None.
- **Downstream:**
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — uses `_seq` values (`[.a, .b]`) and `_seq_of(_label)` for `param_order` and constructive factories, and marks `_seq_of`'s `elem` parameter `pos`.
  - [Dynamic Runtime Proofs](dynamic_runtime_proofs.md) — composes its internal `⊆` proof floor with the `_seq` / `has [...]` / `_seq_of` inclusion rules defined here (needed for `param_order: _seq_of(_label)` signature checks).
  - [Enumerable Protocol and `for` Loops](enumerable_and_for_loops.md) — supplies the `_Enumerable` implementation for `_seq`.
  - [Range and Built-In Set Introspection](set_and_range_introspection.md) — coordinates range-based slicing on `_seq` alongside `std/string`'s `slice_range`.
  - [Parameter-Dependent Result Constraints](dependent_result_constraints.md) — optional enabler for tighter return constraints on generic sequence helpers (e.g., `push` or `empty`).

STATUS: Draft

# Proposal: Range and Built-In Set Introspection

> [!Note]
> This is a placeholder proposal recording an open specification gap. The exact introspection API and *traits* remain open.

## Problem

Real Chirp libraries already rely on inspecting the internal structure of built-in *sets* and *natures*, using ad-hoc, undocumented bootstrap intrinsics:

- [lib/chirp/std/string.chirp](../../lib/chirp/std/string.chirp) relies on `_range_bounds(r)`—which returns an undocumented *record* with ad-hoc fields (`is_range`, `has_lower`, `lower_inclusive`, `lower`, `has_upper`, `upper_inclusive`, `upper`)—solely to validate and extract endpoints from `start..end` in `slice_range`.
- [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) exposes `_is_struct_nature(v)` as a one-off predicate for `_struct_nature` (noted with a `TODO` about nature categories), while other built-in *sets* and *natures* (*enumerated sets*, *shapes*, *signatures*, *enum-definitions*, *dereference sets*, *composed sets*, *label sets*) have no uniform introspection mechanism.

As [quick_intro.md](../guide/quick_intro.md#teasers) highlights, *range sets* generalize to memory spans (`from..=to`) and iterator slices (`start..end`), so range introspection is central to libraries and not just an internal `std/string` helper.

## Goals

- Replace ad-hoc, undocumented intrinsics like `_range_bounds` with a clean, specified introspection model for *range sets* (and, where appropriate, other built-in *sets* and *natures*), marking single-parameter bootstrap query functions `pos` per [Explicit Positional Arguments](explicit_positional_arguments.md).
- Allow standard library and user code (such as `slice_range` and span utilities) to constrain and unpack ranges cleanly using standard Chirp *sets*, *shapes*, and *match* patterns.

## Open questions

- **Range representation vs. *trait*:** Should range endpoint inspection be exposed via a built-in *nature* constraint (such as `_range` or `_Range` *trait*), a *struct*/*enum*-structured descriptor returned by a specified bootstrap function, or a `match`-friendly *shape* / *sum* of bound descriptors (replacing boolean flag bags like `has_lower` / `lower_inclusive`)?
- **Distinguishing half-open, closed, and one-sided ranges:** How should consumers distinguish `a..b`, `a..=b`, `<=b`, `>=a`, etc., and can `_range` constraints be refined by bound *nature* (e.g. a range of `Iter` or `int`)?
- **Broader set/nature introspection:** Should `_is_struct_nature` generalize to an enum or *set* of *nature* kinds (built-in—including `_seq` once [Unified Single-Nature Sequences](unified_sequences.md) retires `_tuple(n)`—*struct-definition*, *enum-definition*, etc.), and what introspection (if any) should exist for *shapes*, *enumerated sets*, *composed sets*, or *signatures* without breaking abstraction or *purity*?

## Dependencies

- **Upstream:**
  - [Unified Single-Nature Sequences](unified_sequences.md) — range-based slicing on `_seq` alongside `std/string`'s `slice_range` motivates a unified range introspection API.
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — determines `pos` conventions for new introspection functions replacing `_range_bounds` and `_is_struct_nature`.
  - [Parameter-Dependent Result Constraints](dependent_result_constraints.md) — optional enabler for generic range/set introspection signatures.
- **Downstream:**
  - [Enumerable Protocol and `for` Loops](enumerable_and_for_loops.md) — optional coordination for range and built-in set enumeration.

STATUS: Draft

# Proposal: Variable-Length Sequences and Collections

> [!Note]
> This is a placeholder proposal recording an open specification gap. The mechanism and surface design remain open.

## Problem

[Tuples and positional constraints](../spec/01_data_model.md#built-in-natures) specifies fixed-arity positional sequences, but Dynamic Chirp currently has no specified variable-length sequence *nature*, *constraint* constructor, or construction/update primitives:

- [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) and [04_bootstrapped_environment.md](../spec/04_bootstrapped_environment.md#dereference-indexing-and-standard-string-iterators) reference an undocumented `_list` *nature* (`natures.list`) with an `_Indexable` *implementation*, and `_mint_finite` comments mention `nature[]`, yet `_list` has no literal syntax, construction primitive, or specification in [01_data_model.md](../spec/01_data_model.md) or [03_core_language.md](../spec/03_core_language.md).
- [examples/with_proposals/lexer.chirp](../../examples/with_proposals/lexer.chirp) assumes a `std/vec` module (`vec.Vec(Token)`, `vec.empty(Token)`, `vec.push(tokens, item=...)`) that cannot currently be implemented in Chirp without a built-in variable-length sequence primitive.

## Goals

- Specify a built-in variable-length sequence *nature* (or family of *natures*) with well-defined *sameness*, indexing (`_Indexable`), enumeration (`_Enumerable`), and value semantics consistent with immutable *values* ([Values](../spec/01_data_model.md#values)).
- Provide a clean *constraint* form (such as homogeneous element *constraints* `Vec(T)` or sequence *shapes*) usable in *struct* slots, parameter *constraints*, and `match` arms.
- Integrate cleanly with [Value-Oriented State Updates](value_updates_and_destructuring.md) and [Tuples](../spec/01_data_model.md#built-in-natures) so building and updating sequences (like token streams or AST child lists) does not require awkward boilerplate.

## Open questions

- **Single untagged *nature* vs. parameterized *nature*:** Should variable-length sequences share one built-in `_list` *nature* (with homogeneous element *sets* expressed as *constraints* over `_list`, e.g. via a predicate or dedicated sequence *shape*), or should `Vec(T)` construct distinct *natures* per element *constraint* / *nature*?
- **Surface syntax vs. standard library:** Should there be dedicated sequence literal or *constraint* syntax (disambiguated from `tuples.md`'s `[a, b]` and `shape [A, B]`), or should sequences be constructed and constrained via bootstrap / `std/vec` primitives backed by a single core sequence *nature*?
- **Indexing and slicing:** What is the exact behavior of `seq[i]` (negative or out-of-bounds indices as **error** vs. `can_index` returning `false`), and how does sequence slicing interact with `std/string`'s `slice_range` and `from..to` ranges?
- **Update ergonomics:** How should element updates (`xs[i] = v`) and appends (`push` / `pop` / concatenation) work under Chirp's value-oriented mutation model?

# `std/seq`: Value-semantic sequence operations

Status — Draft.

Provide a standard `std/seq` module for constructing, slicing, querying, and transforming `_seq` *values* in pure Chirp, backed by three minimal bootstrap intrinsics.

## Motivation and `std/vec` consolidation

The bootstrapped environment already provides the immutable, value-semantic sequence *nature* `_seq`, literal syntax `[...]`, indexing (`xs[i]`), path updates on mutable bindings (`xs[i] = v`), `_Enumerable` traversal, `_seq_len`, and homogeneous element *constraints* `_seq_of(T)`. However, user code currently has no way to grow, slice, or concatenate sequences of dynamic length.

The rough-sketch [lexer design target](../../design_targets/lexer.chirp) imports a hypothetical `std/vec` with `vec.Vec(T)`, `vec.empty(T)`, and `vec.push`, while the [conformance runner design target](../../design_targets/test_conformance.chirp) imports `std/seq`. Introducing a separate nominal `Vec(T)` *nature* would duplicate `_seq` and work against Chirp's split between *natures* and *constraints*: a sequence of `Token` *values* is simply a `_seq` constrained by `_seq_of(Token)`, initialized with `[]`.

Consolidating on `std/seq` keeps one sequence *nature* across the language and lets the lexer retrofit cleanly:

```chirp
let seq = _import("std/seq");

let pub LexResult = struct {
    tokens: _seq_of(Token) = [],
    errors: _seq_of(LexError) = [],
};

// Accumulating into a constrained sequence binding:
out.tokens = out.tokens |> seq.push(item);
```

## Bootstrap intrinsics

Add three *pure*, terminating *value producers* to `lib/chirp/boot/03_stdlib_support.chirp` (following the pattern of `_str_len` and `_str_slice`):

- `_seq_push(pos xs: _seq, pos value: _any): _seq` (`seq.push`): yields a new `_seq` containing all elements of `xs` in order followed by `value`.
- `_seq_concat(pos left: _seq, pos right: _seq): _seq` (`seq.concat`): yields a new `_seq` containing all elements of `left` in order followed by all elements of `right` in order.
- `_seq_slice(pos xs: _seq, start: u64, end: u64): _seq` (`seq.slice`): yields the half-open slice of `xs` from index `start` (inclusive) to `end` (exclusive). `start <= end` and `end <= _seq_len(xs)` MUST hold. Equal bounds yield `[]`.

All other `std/seq` operations are implemented in pure Chirp on top of these three intrinsics, `_seq_len`, `_Indexable`, and `_Enumerable`.

## Module API (`std/seq`)

### Sets and basic queries

- `let pub final non_empty = { xs: _seq | _seq_len(xs) > 0 };` — the *set* of non-empty sequences, usable directly as a *constraint*, in `if (xs ∈ seq.non_empty)`, or in `match`.
- `len(pos xs: _seq): u64` — yields `_seq_len(xs)`.
- `is_empty(pos xs: _seq): bool` — yields `_seq_len(xs) == 0`.

### Element access

- `first(pos xs: non_empty)` — yields `xs[0]`.
- `last(pos xs: non_empty)` — yields `xs[_seq_len(xs) - 1]`.
- `get(pos xs: _seq, pos index: u64, default = nothing)` — yields `xs[index]` when `index < _seq_len(xs)`, and `default` (defaulting to `std/optional.nothing`) otherwise.

Requiring `non_empty` on `first` and `last` avoids flat-optionality ambiguity when a sequence may contain `nothing`. Similarly, `get` defaults to `nothing` for convenience on sequences whose elements exclude `nothing`, while allowing callers over `_any` to supply a distinct `default` sentinel or guard `xs[index]` with `index < seq.len(xs)`.

### Construction and structural updates

- `push(pos xs: _seq, pos value: _any): _seq` — yields a sequence with `value` appended to the end of `xs`.
- `pop(pos xs: non_empty): has { rest: _seq, value: _any }` — yields `{ rest = _seq_slice(xs, start=0, end=_seq_len(xs) - 1), value = xs[_seq_len(xs) - 1] }`.
- `concat(pos left: _seq, pos right: _seq): _seq` — yields the concatenation of `left` followed by `right`.
- `flatten(pos seqs: _seq_of(_seq)): _seq` — concatenates a sequence of sequences in order (`seq.flatten([])` yields `[]`).
- `slice(pos xs: _seq, start: u64 = 0, end: optional(u64) = nothing): _seq` — yields the half-open slice `[start, resolved_end)`, where `resolved_end` is `end` if `end != nothing` and `_seq_len(xs)` otherwise. `start <= resolved_end` and `resolved_end <= _seq_len(xs)` MUST hold.
- `reverse(pos xs: _seq): _seq` — yields a sequence containing the elements of `xs` in reverse order.
- `from(pos source: { v | _is_finite(v) }): _seq` — materializes any certified finite `_Enumerable` *value* (such as a range, finite *set*, `str.lines`, or `str.split`) into a `_seq` in traversal order.

### Higher-order transforms and queries

Callback parameters are constrained to `_Callable` rather than `(pos x: _any) -> _any`, because *signature* *constraints* are contravariant in their input *parameter spaces* and would otherwise reject callables with narrower element *constraints* (such as `fn(pos n: int) => n * 2`). Each element is passed positionally when invoking the callback; an incompatible element or non-`bool` predicate result is an **error** at invocation time.

- `map(pos xs: _seq, pos f: _Callable): _seq` — invokes `f(x)` for each element `x` of `xs` in order and yields the resulting sequence.
- `filter(pos xs: _seq, pos pred: _Callable): _seq` — invokes `pred(x)` (which MUST yield a `bool`) for each element `x` of `xs` in order and yields a sequence of the elements for which `pred(x)` is `true`.
- `fold(pos xs: _seq, initial: _any, pos f: _Callable)` — left fold: starts with `acc = initial`, updates `acc = f(acc, x)` for each `x` of `xs` in order, and yields the final `acc`.
- `any(pos xs: _seq, pos pred: _Callable): bool` — short-circuiting check yielding `true` if `pred(x)` yields `true` for some element of `xs`.
- `all(pos xs: _seq, pos pred: _Callable): bool` — short-circuiting check yielding `true` if `pred(x)` yields `true` for every element of `xs`.
- `find(pos xs: _seq, pos pred: _Callable, default = nothing)` — yields the first element `x` of `xs` for which `pred(x)` yields `true`, or `default` (`nothing` by default) if none matches.
- `contains(pos xs: _seq, pos value: _any): bool` — yields `true` if any element of `xs` is the *same* as `value`.
- `index_of(pos xs: _seq, pos value: _any): optional(u64)` — yields the lowest index `i` such that `xs[i] == value`, or `nothing` if absent.

## Design notes

- **`push` vs. `append` and `concat` vs. `flatten`**: `push` appends a single element and pairs naturally with `pop`; `concat` joins two sequences; `flatten` joins a sequence of sequences. The draft calls in [test_conformance.chirp](../../design_targets/test_conformance.chirp) (`seq.append(xs, x)` and `seq.concat([...])`) correspond to `seq.push(xs, x)` and `seq.flatten([...])`.
- **No `_Add` on `_seq`**: Consistent with `string`, `_seq` does not implement `_Add` for concatenation; use `seq.concat` explicitly.
- **Pipe ergonomics**: Every operation takes its primary sequence as its first `pos` parameter so pipelines read left to right (`items |> seq.filter(is_valid) |> seq.map(render)`).
- **Homogeneous element *constraints***: In Dynamic Chirp, assigning `out.tokens = out.tokens |> seq.push(tok)` checks `result ∈ _seq_of(Token)` on the resulting sequence *value*. Static Chirp can later refine `_seq_push`, `_seq_concat`, and `_seq_slice` *value-ranges* to preserve `_seq_of(T)` statically without changing the surface API.

## Scope and future additions

v0.2 intentionally defers ordering- and multiset-based helpers (`sort` / `sorted`, `dedup`, and `subtract` from [baseline_stdlib.md](../post-v0.2/baseline_stdlib.md) and [test_conformance.chirp](../../design_targets/test_conformance.chirp)), as well as lazy iterator combinators (`std/iter`), to follow-up proposals once `std/seq`'s core surface is established.

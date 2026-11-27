STATUS: READY TO GO

# Proposal: Dereference Sets, Indexing, and Read-Only Iterators

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–6, Appendices A–B, and `00_fundamental.chirp` once adopted.
>
> **Summary of approach:**
> - **Pure dereference protocol (`_Dereferenceable`, Layer 1 & 4):** Introduces a built-in *dereferenceable trait* with a *predicate* `can_deref` (distinguishing valid positions from past-the-end/empty sentinels without null-termination assumptions) and a *pure* *callable* `deref`.
> - **Dereference sets (`@S`, Layer 1 & 3):** Uses prefix `@` to construct a built-in *set* containing all *dereferenceable* *values* whose target *belongs* to `S`. Unifies `match`-based iterator dispatch, safe lookahead predicates, and control-flow refinement (`it ∈ @S` proves `*it` is in-bounds and *belongs* to `S`).
> - **Unary `*` and `_Indexable` (`base[idx]`, Layer 3 & 4):** Adds prefix `*` for dereferencing *values* proven to *belong* to `@_any`, and backs the existing `[...]` grammar production with a pure `_Indexable` trait.
> - **Read-only iterators over immutable *values* (Layer 3 & 6):** Models iterators (such as `StringIter`) as immutable *struct-values* with total lexicographical `_Orderable` ordering for `start..cur` ranges, while Compiled Runtime represents sliced `string` *values* as zero-copy views with no separate `string_view` *nature*.

---

## 1. Data model additions ([01_data_model.md](../01_data_model.md))

### Built-in traits

#### Dereferenceable

A *dereferenceable* is a *value* whose *nature* *implements* the *dereferenceable trait*.

The *dereferenceable trait* requires two operations:

- `can_deref`:
  - MUST be a [*predicate*](../01_data_model.md#predicates).
  - Takes a single argument `{self = v}` where `v` has the implementing *nature*.
  - Yields `true` if `v` currently designates a readable target *value*, and `false` otherwise (for example, a past-the-end iterator or empty handle).
- `deref`:
  - MUST be a *pure* [*callable*](../01_data_model.md#callable) that is a *value producer* over every `{self = v}` where `v` has the implementing *nature* and `can_deref` yields `true`.
  - Takes `{self = v}` and yields the target *value* designated by `v`.

An *implementation* of the *dereferenceable trait* has the following **obligations**:

- `can_deref` respects *sameness*: if `x` and `y` are the *same*, `can_deref` has the same outcome for both.
- `deref` respects *sameness*: if `x` and `y` are the *same* and `can_deref` yields `true`, `deref` has the same outcome for both and, on normal completion, yields *same* *values*.

> [!Note]
> Because `deref` is a *callable*, its `result_space` operation supplies a sound *value-range* of dereferenced targets for any candidate subset of the implementing *nature*. No separate range operation is required on the trait.

#### Indexable

An *indexable* is a *value* whose *nature* *implements* the *indexable trait*.

The *indexable trait* requires two operations:

- `can_index`:
  - MUST be a [*predicate*](../01_data_model.md#predicates).
  - Takes `{self = v, index = k}` where `v` has the implementing *nature* and `k` is any *value*.
  - Yields `true` if indexing `v` at `k` designates a readable *value*, and `false` otherwise.
- `index`:
  - MUST be a *pure* *callable* that is a *value producer* over every `{self = v, index = k}` where `v` has the implementing *nature* and `can_index` yields `true`.
  - Yields the *value* at `k` in `v`.

An *implementation* of the *indexable trait* has the **obligation** that both `can_index` and `index` respect *sameness* in both `self` and `index`.

### Set natures

#### Dereference sets

A *dereference set* has a distinct built-in *nature* implementing the *set trait*. It is formed from a single operand `S`, called its *target constraint*, which MUST be a *set*.

- Mathematical belonging: a *value* `v` *belongs* to the *dereference set* `@S` if and only if:
  - `v`'s intrinsic *nature* *implements* the *dereferenceable trait*; and
  - Evaluating `can_deref` on `{self = v}` completes normally with `true`; and
  - Evaluating `deref` on `{self = v}` completes normally with a *value* `t` that *belongs* to `S`.
- Testing whether `v` *belongs* to `@S` proceeds in the following deterministic order:
  1. Check whether `v`'s *nature* *implements* the *dereferenceable trait*. If not, yield `false` immediately.
  2. *Invoke* that *nature*'s `can_deref` with `{self = v}`. If it yields `false`, yield `false` immediately. If it diverges, **panics**, or triggers an **error**, the belonging test fails in the same way.
  3. *Invoke* that *nature*'s `deref` with `{self = v}`. If it diverges, **panics**, or triggers an **error**, the belonging test fails in the same way.
  4. Test whether the yielded target *value* `t` *belongs* to `S`; its outcome is the outcome of the belonging test.
- Two *dereference sets* `@A` and `@B` are the *same* if and only if `A` and `B` are the *same*.

> [!Note]
> - `@_any` is the *set* of all *dereferenceable* *values* for which `can_deref` holds (in-bounds iterators and valid read-only handles).
> - `_Dereferenceable \ @_any` is the *set* of all exhausted or sentinel *dereferenceable* *values* (such as past-the-end iterators).
> - *Sameness* of *dereference sets* is purely structural (`(@A) == (@B)` iff `A == B`) and never consults the *trait registry*.

---

## 2. Execution model additions ([02_exec_model.md](../02_exec_model.md))

### Registry stability of dereference sets

Because `v ∈ @S` checks for the *presence* (never the absence) of a `_Dereferenceable` *implementation* on `_nature_of(v)`:

- Once `v ∈ @S` holds in a registry state `R`, the `_Dereferenceable` lookup remains satisfied in every *permitted extension* of `R`.
- Consequently, committing `v ∈ @S` to a persistent *binding*, *struct* slot, or *invocation* argument while `_Dereferenceable` is open requires only that `can_deref`, `deref`, and the target test `t ∈ S` are registry-stable in `R`. It does NOT require sealing `_Dereferenceable`.
- Committing `v ∈ (~@_any)` (or any negative dependence on `v ∉ _Dereferenceable`) to a persistent commitment while `_Dereferenceable` is open requires sealing `_Dereferenceable`, unless `v`'s *nature* already *implements* `_Dereferenceable` (in which case `v ∈ ~@_any` depends only on `can_deref(self=v)` being `false` and registry-stable).

> [!Note]
> For a concrete iterator *nature* such as `StringIter` that already *implements* `_Dereferenceable`, `at_eof = StringIter \ @_any` depends only on `can_deref` (which is `pos < str.len(src)`), so binding an EOF iterator to `at_eof` is registry-stable even while `_Dereferenceable` remains open.

### Evaluating dereference and indexing

- Evaluating a dereference expression `*expr`:
  1. Evaluate `expr` in a value context, yielding `v`.
  2. `v` MUST *belong* to `@_any` (its *nature* MUST *implement* `_Dereferenceable`, and `can_deref(self=v)` MUST yield `true`).
  3. *Invoke* that *nature*'s `deref` on `{self = v}` and yield the resulting *value*.
- Evaluating an indexing expression `base[idx]`:
  1. Evaluate `base` in a value context, yielding `v`, then evaluate `idx` in a value context, yielding `k`.
  2. `v`'s *nature* MUST *implement* `_Indexable`, and `can_index(self=v, index=k)` MUST yield `true`.
  3. *Invoke* that *nature*'s `index` on `{self = v, index = k}` and yield the resulting *value*.

---

## 3. Core language additions ([03_core_language.md](../03_core_language.md))

### Dereference sets (`@S`)

- The prefix operator `@` takes an operand expression, which MUST yield a *set* `S`, and yields the *dereference set* `@S`.
- Passing a non-*set* *value* to `@` (such as `@'/'` instead of `@{'/'}`) is an **error**.

> [!Note]
> Requiring a *set* operand preserves Chirp's rule that values are never implicitly coerced into singleton *sets* ([03_core_language.md](../03_core_language.md#set-expressions-and-operators)). Without this rule, `@small` (where `small = {1, 2}`) would be ambiguous between "points to `1` or `2`" and "points to the set `{1, 2}`". In a set-based match, `small => ...` selects either integer and `{small} => ...` selects the set itself.

### Unary dereference (`*expr`) and indexing (`base[idx]`)

- Prefix `*` evaluates `*expr` according to [Evaluating dereference and indexing](#evaluating-dereference-and-indexing).
- Postfix `base[idx]` evaluates indexing according to [Evaluating dereference and indexing](#evaluating-dereference-and-indexing).

### Lexical additions ([appendix_a_lexical.md](../appendix_a_lexical.md))

Add `@` as a single-character token for dereference-set construction. It is a separate token even when adjacent to an identifier, as in `@int`.

### Grammar additions ([appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

Replace the provisional `"->" <prefix>` alternative with `"@" <prefix>` and add unary `"*" <prefix>`:

```bnf
<prefix> ::= <postfix> | "~" <prefix> | "!" <prefix> | "-" <prefix>
           | "@" <prefix> | "*" <prefix> | <comparison-prefix> <prefix>
```

`<postfix> "[" <expression> "]"` is already present in [appendix_b_grammar.bnf](../appendix_b_grammar.bnf#L53) and maps to `_Indexable`.

> [!Note]
> Prefix `@` binds tighter than `∪`, `∩`, `\`, and `..`, so `@(a ∪ b)` groups the union while `@a ∪ @b` parses as `(@a) ∪ (@b)` (which is *coextensive* with `@(a ∪ b)`). Prefix `*` binds tighter than binary `*`, `/`, `%`, matching standard precedence and remaining unambiguous in prefix vs. infix position.

---

## 4. Bootstrapped environment & standard iterator model ([04_bootstrapped_environment.md](../04_bootstrapped_environment.md))

### Bootstrap traits (`00_fundamental.chirp`)

`00_fundamental.chirp` defines and registers `_Dereferenceable` and `_Indexable`:

```chirp
let pub _Dereferenceable = _make_trait((Self: _nature) => struct {
    can_deref: predicates ∩ ((self: Self) -> {true, false}),
    deref:     _pure_fn ∩ _Callable,
    | deref ∈ ((self: { x: Self | can_deref(self=x) }) -> _any)
});

let pub _Indexable = _make_trait((Self: _nature) => struct {
    can_index: predicates ∩ ((self: Self, index) -> {true, false}),
    index:     _pure_fn ∩ _Callable,
    | index ∈ ((self: Self, index | can_index(self=self, index=index)) -> _any)
});

register(key="traits.dereferenceable", value=_Dereferenceable);
register(key="traits.indexable", value=_Indexable);
```

### `belongs_range` on *dereference sets*

For a *dereference set* `@S` and a candidate *set* `C`:

1. Let `ns = _natures_in_set(C)`.
2. If `_is_finite(ns)`:
   - For each `N ∈ ns`:
     - If `N` does not *implement* `_Dereferenceable`, note `false` is possible.
     - Otherwise, let `impl = _implementation(trait=_Dereferenceable, nature=N)`.
       - Query `can_deref` over `C ∩ N`. If `{false}` is possible, note `false` is possible.
       - If `{true}` is possible, compute the target candidate set `T = impl.deref`'s `result_space` over `shape { self: C ∩ N ∩ { x: N | impl.can_deref(self=x) } }`, and query `S`'s `belongs_range` on `T`, recording any possible Boolean outcomes.
   - Return the nonempty subset of `{true, false}` recorded (`{true}`, `{false}`, or `{true, false}`).
3. Otherwise return `{true, false}`.

### Read-only string iterators (`std/string`)

A read-only iterator over an immutable `string` is an ordinary *struct-definition* implementing `_Dereferenceable`, `_Indexable`, and `_Orderable`:

```chirp
let pub Iter = struct {
    src: string,
    pos: u64 = 0,
    | pos <= len(src)
};
```

- `_Dereferenceable`:
  - `can_deref(self)` is `self.pos < len(self.src)`.
  - `deref(self)` returns `char_at(src=self.src, index=self.pos)` (with `result_space` contained in `char`).
- `_Indexable` (pure relative lookahead from the iterator position):
  - `can_index(self, index)` holds when `index ∈ u64` and `self.pos + index < len(self.src)`.
  - `index(self, index)` returns `char_at(src=self.src, index=self.pos + index)`.
- `_Orderable` (satisfying the total-order **obligation** of [03_core_language.md](../03_core_language.md#ordering-and-ranges)):
  - Lexicographical order on `(self.src, self.pos)` (using `string`'s total lexicographical order over Unicode code points, then `u64` numerical order).
  - For any two iterators into the same `src`, `a <= b` reduces directly to `a.pos <= b.pos`.
- Pure stepping (`next(it)` / `advance(it, count=n)`):
  - Clamps `pos + count` to `len(src)` (yielding the past-the-end `Iter` rather than trapping). Consequently, if `it ∈ @_any`, `next(it)` is always a valid `Iter` (either in-bounds or past-the-end), so lookahead predicates never need null-termination.
- Slicing (`slice_range`):
  - Accepts a half-open range `start..end` of `Iter` whose endpoints satisfy `start.src == end.src` and `start.pos <= end.pos`, and yields a `string` *value*.

---

## 5. Static analysis & compiled runtime ([05_static_analysis.md](../05_static_analysis.md), [06_compiled_runtime.md](../06_compiled_runtime.md))

### Control-flow refinement & proof floor

- **Dereference narrowing:** Establishing `it ∈ @S` establishes both `it ∈ @_any` (making `*it` provably error-free) and `*it ∈ S`.
- **Target disjointness:** If `A` and `B` are established disjoint (`A ∩ B` is *coextensive* with `{}`), then `(@A) ∩ (@B)` is established disjoint.
- **Exhaustiveness over `match (cur)`:** For `cur: StringIter`, the arms covering `~@_any` (past-the-end) and `@char` (in-bounds) are exhaustive, because every `StringIter` either satisfies `can_deref` (yielding a `char`) or does not.
- **Indexing safety:** Static Chirp MUST establish `can_index(self=v, index=k)` for every reachable `v[k]`.

### Compiled runtime representation

- **Iterator layout:** When an immutable backing `string` is shared across iterators in a scope (or held in an immutable/unmodified binding), Compiled Runtime MAY represent `StringIter` as `(ptr, end_ptr)` or a single pointer offset alongside the backing buffer, and MAY elide the `src` comparison in `a <= b` whenever `a.src == b.src` is statically established.
- **Zero-copy `string` slices:** Because `string` *values* are immutable in Chirp's data model, `str.slice_range(start..cur)` returns an ordinary `string` whose compiled runtime representation MAY share the underlying buffer as a `(ptr, len)` slice without copying bytes. This eliminates the need for a separate `string_view` *nature* while preserving direct sameness comparisons against string literals (`lexeme == "let"`).

---

## 6. Worked examples

> [!Note]
> All examples below are informational. Examples using `cur + n` use the `_Add` stepping protocol from [Addition and subtraction](../03_core_language.md#addition-and-subtraction).

```chirp
let str = _import("std/string");

let whitespace   = {' ', '\t', '\r', '\n'};
let ascii_digit  = '0'..='9';
let delimiter_ch = {'(', ')', '{', '}', ',', ';', ':'};

// Exhausted (past-the-end) iterator set — registry-stable for StringIter.
let at_eof = str.Iter \ @_any;

// Pure, bounds-safe lookahead set (no null-termination required).
let comment_start = { it: str.Iter ∩ @{'/'} | (it + 1) ∈ @{'/'} };

// Generic pure prefix-matching set constructor over read-only string iterators.
let starts_with = (prefix: string) =>
    { it: str.Iter | str.has_prefix_at(it=it, prefix=prefix) };

let classify_step = (cur: str.Iter) => match (cur) {
    at_eof          => "eof",
    @whitespace     => "ws",
    comment_start   => "comment",
    starts_with("..=") => "dot_dot_eq",
    starts_with("..")  => "dot_dot",
    @delimiter_ch   => do {
        // Control-flow refinement proves `cur ∈ @delimiter_ch ⊆ @_any`,
        // so `*cur` is statically safe and constrained to `delimiter_ch`.
        let ch: delimiter_ch = *cur;
        "delim"
    },
    @ascii_digit    => "number",
    _any            => "other",
};

// Slicing from an iterator range yields a `string` (zero-copy in Compiled Runtime):
let read_digits = (start: str.Iter) => do {
    let mut cur: str.Iter = start;
    while (cur ∈ @ascii_digit) do {
        cur = cur + 1;
    }
    // `start..cur` is a half-open range of `str.Iter` sharing `start.src`.
    str.slice_range(start..cur)
};
```

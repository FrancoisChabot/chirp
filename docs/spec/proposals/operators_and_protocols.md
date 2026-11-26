# Proposal: Operators (`∉`, `||`, Ordering Comparisons) and Additive/Subtractive Protocols

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–5, Appendices A–B, and `00_fundamental.chirp` once adopted.
>
> **Summary of approach:**
> - **Not-belongs operator (`∉` / `_notin`, Layer 3):** Adds `lhs ∉ rhs` as direct sugar for `!(lhs ∈ rhs)`, eliminating double-parenthesized negations (`!(x ∈ S)`) in set-heavy code.
> - **Spec completion for `||` and ordering comparisons (Layer 3 & Appendices A–B):** Aligns Appendices A–B with [03_core_language.md](../03_core_language.md#ordering-and-ranges) and existing examples by specifying short-circuit `||` and `<`, `<=`/`≤`, `>`, `>=`/`≥` dispatched through `_Orderable`.
> - **Trait-dispatched `_Add` and `_Sub` (Layer 3 & 4):** Replaces hardcoded integer-only `+` / `-` with pure traits supporting heterogeneous right-hand operands (such as `StringIter + u64 -> StringIter` and `StringIter - StringIter -> int`), enabling ergonomic iterator arithmetic (`cur + 1`, `cur += 1`, `end - start`).

---

## 1. Lexical & grammar additions ([appendix_a_lexical.md](../appendix_a_lexical.md), [appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

### Lexical additions ([appendix_a_lexical.md](../appendix_a_lexical.md))

1. Add `_notin` as the ASCII spelling of `∉` (mapped by the lexer to `∉` before parsing, matching `_in` → `∈`).
2. Add the following tokens to the operator table:

| Role | Tokens |
| --- | --- |
| Boolean disjunction | `\|\|` |
| Ordering comparisons | `<` `<=` `≤` `>` `>=` `≥` |
| Non-belonging | `∉` (ASCII: `_notin`) |

The lexer maps `<=` to `≤` and `>=` to `≥` (or produces equivalent comparison tokens).

### Grammar additions ([appendix_b_grammar.bnf](../appendix_b_grammar.bnf#L43-L46))

Insert `<disjunction>` below `<conjunction>` and expand `<comparison-op>`:

```bnf
<expression> ::= <disjunction>
<disjunction> ::= <conjunction> | <disjunction> "||" <conjunction>
<conjunction> ::= <comparison> | <conjunction> "&&" <comparison>
<comparison> ::= <union> | <union> <comparison-op> <union>
<comparison-op> ::= "==" | "!=" | "∈" | "∉" | "⊆" | "⊂"
                  | "<" | "≤" | ">" | "≥"
```

> [!Note]
> If [receiver_and_pipe_calls.md](receiver_and_pipe_calls.md) is also adopted, `<comparison>` wraps `<pipe>` rather than `<union>`. Comparisons remain non-associative (chaining `a < b < c` is a syntax error).

---

## 2. Core language semantics ([03_core_language.md](../03_core_language.md))

### Not-belongs (`∉`)

Evaluating `lhs ∉ rhs`:

1. Evaluate `lhs` in a value context (yielding `v`), then evaluate `rhs` in a value context (yielding `S`).
2. `S` MUST be a *set* (matching [Set expressions and operators](../03_core_language.md#set-expressions-and-operators)).
3. Evaluate `v ∈ S`:
   - If it yields `true`, yield `false`.
   - If it yields `false`, yield `true`.
   - If it diverges, **panics**, or triggers an **error**, `lhs ∉ rhs` fails in the same way.

### Logical disjunction (`||`)

Evaluating `lhs || rhs`:

1. Evaluate `lhs` in a value context; the yielded *value* MUST *belong* to `bool`.
2. If `lhs` yields `true`, yield `true` immediately without evaluating `rhs`.
3. If `lhs` yields `false`, evaluate `rhs` in a value context; the yielded *value* MUST *belong* to `bool`, and its *value* is the result of `lhs || rhs`.

### Ordering comparisons (`<`, `≤`, `>`, `≥`)

Evaluating `lhs <op> rhs` for `<op>` in `{<, ≤, >, ≥}`:

1. Evaluate `lhs` (yielding `a`), then `rhs` (yielding `b`), each in a value context.
2. `a` and `b` MUST have the *same* intrinsic *nature* `N`, and `N` MUST *implement* the [*orderable trait*](../03_core_language.md#ordering-and-ranges) (`_Orderable`).
3. Dispatch through `N`'s `_Orderable` implementation (`le`):
   - `a ≤ b` yields `le(left=a, right=b)`.
   - `a < b` yields `le(left=a, right=b) && !_same(left=a, right=b)`.
   - `a ≥ b` yields `le(left=b, right=a)`.
   - `a > b` yields `le(left=b, right=a) && !_same(left=a, right=b)`.

> [!Note]
> Because `a` and `b` MUST share the same *nature*, comparing values of different natures (such as `3 < 'a'`) is an **error**, matching range formation ([03_core_language.md](../03_core_language.md#ordering-and-ranges)).

### Trait-dispatched addition (`+`) and subtraction (`-`)

Evaluating `lhs + rhs` (and symmetrically `lhs - rhs`):

1. Evaluate `lhs` (yielding `a`), then `rhs` (yielding `b`), each in a value context.
2. Let `N = _nature_of(a)`. `N` MUST *implement* `_Add` (respectively `_Sub`).
3. Let `impl` be `N`'s *implementation* of `_Add` (respectively `_Sub`).
4. *Invoke* `impl.add` (respectively `impl.sub`) with `{self = a, rhs = b}` (which MUST *belong* to `impl.add`'s *parameter space*), and yield its resulting *value*.

> [!Note]
> Dispatching through the left operand's *nature* while allowing `impl.add`'s *parameter space* to specify the `rhs` constraint (and an optional whole-record invariant) supports both homogeneous arithmetic (`int + int -> int`) and heterogeneous iterator/offset stepping (`StringIter + u64 -> StringIter`, `StringIter - StringIter -> int`).

---

## 3. Bootstrapped environment additions ([04_bootstrapped_environment.md](../04_bootstrapped_environment.md))

### Bootstrap traits (`00_fundamental.chirp`)

```chirp
let pub _Add = _make_trait((Self: _nature) => struct {
    // Pure callable accepting at least {self: Self, rhs: rhs_domain} and yielding a value.
    rhs_domain: _Set,
    add:        _pure_fn ∩ _Callable,
    | add ∈ ((self: Self, rhs: rhs_domain) -> _any)
});

let pub _Sub = _make_trait((Self: _nature) => struct {
    rhs_domain: _Set,
    sub:        _pure_fn ∩ _Callable,
    | sub ∈ ((self: Self, rhs: rhs_domain) -> _any)
});

register(key="traits.add", value=_Add);
register(key="traits.sub", value=_Sub);
```

- An *implementation* of `_Add` or `_Sub` has the **obligation** that `add` / `sub` respects *sameness* in both `self` and `rhs`.
- The built-in `int` *nature* receives standard `_Add` and `_Sub` *implementations* with `rhs_domain = int` and exact integer arithmetic (whose `result_space` preserves tight range bounds, e.g., `(0..=10) + (1..=2) ⊆ 1..=12`).
- Read-only iterators (such as `str.Iter` in [dereference_and_iterators.md](dereference_and_iterators.md)) can implement:
  - `_Add` with `rhs_domain = u64` (stepping forward, clamped at `len(src)`), and
  - `_Sub` with `rhs_domain = u64` (stepping backward, clamped at `0`) or a dedicated distance helper for `end - start` when `end.src == start.src`.

> [!Note]
> If an implementation needs a partial domain (such as disallowing out-of-bounds subtraction rather than clamping), a variant using a whole-record `can_add` predicate (mirroring `_Indexable` in [dereference_and_iterators.md](dereference_and_iterators.md)) can also be supported; clamping on `str.Iter + u64` avoids spurious panics during lookahead and matches `advance` in [examples/lexer.chirp](../../../examples/lexer.chirp#L136-L140).

---

## 4. Static analysis additions ([05_static_analysis.md](../05_static_analysis.md))

- **Refinement of `∉`:** On the true branch of `x ∉ S`, refine `x`'s constraint to `current ∩ (~S)`; on the false branch, refine `x`'s constraint to `current ∩ S` (identical to `!(x ∈ S)`).
- **Short-circuit refinement of `||`:** When evaluating `rhs` in `lhs || rhs`, assume `lhs == false` (applying all false-branch refinements from `lhs`). On the false branch of `lhs || rhs`, both `lhs == false` and `rhs == false` hold.
- **Ordering refinement:** On the true branch of `a < b`, `a ≤ b`, `a > b`, or `a ≥ b` for ordered bounds, refine interval/range constraints accordingly (for example, `i < str.len(s)` establishes `i ∈ 0..str.len(s)`).
- **Result-space propagation for `+` / `-`:** For `lhs + rhs` with candidate constraints `L` and `R`, query `impl.add`'s `result_space` over `shape { self: L, rhs: R }` for each possible *nature* in `_natures_in_set(L)` (and require every such *nature* to implement `_Add` with `R ⊆ impl.rhs_domain`).

---

## 5. Worked examples

> [!Note]
> All examples below are informational.

```chirp
// Clean `∉` instead of `!(... ∈ ...)`:
while (cur ∈ ->_any && *cur ∉ line_break) do {
    cur += 1;
}

// Or directly via dereference sets + `∉`:
while (cur ∈ ->_any && cur ∉ ->line_break) do {
    cur += 1;
}

// Short-circuit `||` and ordering comparisons:
let is_valid_hex_len = (n: u64) => n >= 1 && n <= 6;
let stop_char = (ch: char) => ch == '\n' || ch == '\r' || ch == '"';

// Heterogeneous iterator stepping via `_Add` (and `+=` from value_updates_and_destructuring.md):
let two_ahead = cur + 2;
cur += 1;
```

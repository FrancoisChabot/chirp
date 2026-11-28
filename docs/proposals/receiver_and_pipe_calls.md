STATUS: needs revision

# Proposal: Leading Unnamed Arguments and the Pipe Operator (`|>`)

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 2–3, Chapter 5, and Appendices A–B once adopted.
>
> **Summary of approach:**
> - **Generalized leading unnamed argument (Layer 3):** Generalizes [Single-argument calls](../spec/03_core_language.md#single-argument-calls) to allow at most one leading unnamed argument alongside named arguments (`advance(cur, count=2)`, `vec.push(tokens, item=tok)`), resolving its target parameter by the same order-independent rule over the *remaining* parameter slots.
> - **Pipe operator `|>` (Layer 3):** Adds left-associative `lhs |> callee(...)` and `lhs |> callee`, desugaring directly to a leading-unnamed-argument call with `lhs` evaluated first.
> - **No `.` collision or inherent impl machinery:** Avoids conflating member lookup (`module.fn`, `struct.slot`) with method dispatch and requires no inherent method tables or trait-in-scope resolution, while eliminating `cur=cur` / `list=tokens` boilerplate across module and helper calls.

---

## 1. Data model impact ([01_data_model.md](../spec/01_data_model.md))

This proposal introduces **no changes** to the data model. Resolution uses only the existing `param_space` and `param_defaults` operations of the [*callable trait*](../spec/01_data_model.md#callable), and *shapes* remain strictly unordered.

---

## 2. Core language additions ([03_core_language.md](../spec/03_core_language.md))

### Leading unnamed argument (replaces [Single-argument calls](../spec/03_core_language.md#single-argument-calls))

A call expression MAY supply at most one unnamed argument, in leading position, optionally followed by zero or more named arguments:

- `callee(arg0)`
- `callee(arg0, k1 = v1, ..., kn = vn)`

Evaluation proceeds as follows:

1. Evaluate `callee`, then `arg0`, then `v1`, ..., `vn` in source order (each in a value context).
2. `callee` MUST be a *callable*. Resolve its `param_space` and `param_defaults` (see [Callable](../spec/01_data_model.md#callable)).
3. The named keys `K = {k1, ..., kn}` MUST be pairwise distinct, and every key in `K` MUST name a declared field of `param_space`.
4. Let `R` be the set of declared field identifiers of `param_space` not in `K`. Determine the target parameter identifier `k` for `arg0` as follows:
   - If `R` has **exact size 1**, `k` is that sole remaining field identifier (whether or not it is present in `param_defaults`).
   - Otherwise, if **exact size 1** of the fields in `R` is absent from `param_defaults`, `k` is that sole remaining non-default field identifier.
   - Otherwise (`R` is empty, or `R` has multiple fields with zero or more than one field absent from `param_defaults`), the call is an **error**.
5. Once `k` is determined, the call proceeds identically to the named call `callee(k = arg0, k1 = v1, ..., kn = vn)` under [Invocation](../spec/02_exec_model.md#invocation): any remaining omitted fields in `R \ {k}` are completed from `param_defaults`, the completed record is validated against `param_space`, and `callee` is *invoked*.

> [!Note]
> - When `n = 0` (`callee(arg0)`), this rule reduces identically to the existing single-argument call rule.
> - Because at most one unnamed argument is ever permitted, parameter declaration order never influences resolution—*shapes* remain completely unordered.
> - Just as with single-argument calls, calling through a multi-field *signature* constraint such as `sig(a: int, b: int -> int)` cannot rely on a leading unnamed argument in Static Chirp when matching *callables* may carry extra defaulted parameters; use named arguments in that case, or call known *callables* directly.

### Pipe operator (`|>`)

The binary pipe operator `lhs |> rhs` chains a value as the leading unnamed argument of a callable on the right-hand side.

- `|>` is **left-associative** and binds tighter than comparison operators (`==`, `!=`, `∈`, `⊆`, `⊂`, `<`, `<=`, `>`, `>=`) and looser than set-algebra operators (`∪`, `\`, `∩`), ranges, and arithmetic.
- The right-hand operand `rhs` MUST have one of two syntactic forms:
  1. **Named/empty call form** `callee()` or `callee(k1 = v1, ..., kn = vn)`:
     - Evaluates `lhs` first (yielding `arg0`), then `callee`, then `v1`, ..., `vn` in source order, and performs the leading-unnamed-argument call `callee(arg0, k1 = v1, ..., kn = vn)`.
     - Supplying an unnamed argument inside `rhs`'s argument list (such as `x |> f(y)` or `x |> f(y, k=v)`) is an **error** (cannot supply two unnamed arguments, and avoids ambiguity with piping into a call that returns a *callable*).
  2. **Bare callable form** `callee` (any non-call `<union>` expression, including a parenthesized call such as `(make_adder(5))` or a member projection such as `str.len`):
     - Evaluates `lhs` first (yielding `arg0`), then `callee`, and performs the single-argument call `callee(arg0)`.

> [!Note]
> - `lhs |> f()` and `lhs |> f` behave identically when `f` is a *callable* (for example, `cur |> skip_trivia` and `cur |> skip_trivia()` both invoke `skip_trivia(cur)`).
> - To pipe into a *callable* returned by a call, parenthesize the call: `5 |> (make_adder(3))` evaluates `5`, then evaluates `make_adder(3)`, then calls the returned *callable* with `5`.
> - Because `|>` binds tighter than `==` and `∈`, expressions like `cur |> peek_at(offset=1) == '/'` and `cur |> peek() ∈ whitespace` work without extra parentheses.

---

## 3. Lexical & grammar additions ([appendix_a_lexical.md](../spec/appendix_a_lexical.md), [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf))

### Lexical additions

Add `|>` to the operator table in [appendix_a_lexical.md](../spec/appendix_a_lexical.md#operators-and-punctuation). Under longest-match scanning, `|>` is lexed as one token distinct from `|` and `>`.

### Grammar additions

Update `<comparison>` and `<arguments>` in [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf#L45-L68):

```bnf
<comparison> ::= <pipe> | <pipe> <comparison-op> <pipe>
<pipe> ::= <union> | <pipe> "|>" <union>

<arguments> ::= ε
              | <expression> <trailing-comma>
              | <fields> <trailing-comma>
              | <expression> "," <fields> <trailing-comma>
```

The core language rule in [Pipe operator](#pipe-operator-) restricts the right-hand `<union>` of `|>` when it is a call expression to have zero unnamed arguments (`callee()` or `callee(k1 = v1, ...)`).

---

## 4. Static analysis additions ([05_static_analysis.md](../spec/05_static_analysis.md))

- For every reachable leading-unnamed-argument call `callee(arg0, k1 = v1, ...)` (including desugared `|>` pipes), Static Chirp MUST establish that every *value* in `callee`'s *constraint* resolves the same valid target parameter rule without ambiguity and that the resulting completed call cannot encounter an **error**.
- Constraint propagation and control-flow refinement treat `lhs |> rhs` identically to its desugared call with `lhs` evaluated first.

---

## 5. Worked examples

> [!Note]
> All examples below are informational.

```chirp
let peek_at(cur: Cursor, offset: u64) => ...;
let advance(cur: Cursor, count: u64 = 1) => ...;

// Leading unnamed argument eliminates `cur=cur`, `list=tokens`, `src=cur.src`:
peek_at(cur, offset=1);
advance(cur, count=2);
advance(cur);
tokens = vec.push(tokens, item=step.item);
let lexeme = str.slice(cur.src, start=start, end=cur.pos);

// Pipe operator gives clean left-to-right receiver style and chaining:
if (cur |> peek_at(offset=1) == '/') do {
    cur = cur |> advance(count=2);
}

tokens = tokens |> vec.push(item=step.item);

let step = raw_cur |> skip_trivia |> scan_next;

// Piping into a returned callable uses explicit parentheses (no ambiguity):
let make_adder(delta: int) => fn(x: int) => x + delta;
let eight = 5 |> (make_adder(3)); // 8

// Ambiguous cases remain errors (preserving unordered shapes):
let sum3(a: int, b: int, c: int = 0) => a + b + c;
sum3(1, c=2);     // error: remaining required parameters are {a, b} (2 fields)
sum3(1, b=2);     // OK: remaining required parameter is {a} (`c` defaults to 0)
sum3(1, b=2, c=3);// OK: sole remaining parameter is {a}
```

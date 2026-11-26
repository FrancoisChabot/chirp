# Proposal: Inline Result Constraints on Lambdas

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–3, Chapter 5, and Appendix B once adopted.
>
> **Summary of approach:**
> - **Inline result constraint on lambda literals (Layer 3):** Allows writing `(params) : R => body` directly on any lambda literal, avoiding the need to duplicate the entire parameter list in a binding's callable-set annotation (`let f: (params) -> R = (params) => body`).
> - **Uses `:` rather than `->` to remain unambiguous:** Keeps `->` exclusively for *callable sets*, avoiding grammatical ambiguity both with parenthesized expressions `(int) => ...` and with higher-order lambdas returning *callable sets* such as `(a: int) : (b: int) -> int => (b: int) => a + b`.
> - **Optional named-function declaration shorthand (Layer 3):** Allows `let [pub] [final] name(params) [: R] = body;` as pure desugaring to `let [pub] [final] name = (params) [: R] => body;`.
> - **Synergy with `_self` recursion:** Supplies the inductive *callable set* constraint directly on a self-recursive lambda literal ([recursion.md](recursion.md)) without signature repetition.

---

## 1. Data model impact ([01_data_model.md](../01_data_model.md))

This proposal introduces **no new natures or traits** to the data model.

A lambda literal with an inline result constraint `R` evaluates to an ordinary *computation* of the built-in *computation nature* (`_lambda`), with one addition to its *signature*:

- A *computation* created from a lambda literal with an inline result constraint `R` records `R` as an optional component of its *signature* (absent when no inline result constraint is written).
- Two *computations* from the same *origin* are the *same* only if both lack an inline result constraint, or both have one and their inline result constraints are the *same*.

> [!Note]
> Recording `R` in the *signature* ensures that `let make = (R: _Set) => (x: int) : R => x;` distinguishes `make(u8)` from `make(int)` (which have different enforced result constraints and runtime checks in Dynamic Chirp). A lambda without an inline result constraint retains its existing Chapter 1 *signature* unchanged.

---

## 2. Execution model additions ([02_exec_model.md](../02_exec_model.md))

### Forming and invoking a result-constrained lambda

When a lambda literal `(params) : R => body` is evaluated:

1. Its *parameter space* and *parameter defaults* are evaluated as usual (in declaration order, in the surrounding scope).
2. The result constraint expression `R` is evaluated once in the **surrounding scope** (after the parameter space and defaults, and before forming the *computation*). Parameter identifiers declared by `params` are NOT in scope inside `R`.
3. `R` MUST yield a *set*.
4. In Dynamic Chirp:
   - Whenever the resulting *computation* is *invoked* and completes normally, it MUST yield a *value* `v` (completing normally without a *value* is an **error**), and `v` MUST *belong* to `R` (with [registry stability](../02_exec_model.md#registry-stability-of-constraints) if the *trait registry* is open and the result is committed to a persistent context; the checked result itself MUST hold in `R_return`).
   - If the *invocation* diverges or **panics**, that outcome propagates unchanged.
5. In Static Chirp:
   - The analyzer MUST establish at formation time that the *computation* *belongs* to the *callable set* `(param_space_without_defaults) -> R`—that is, for every valid argument *belonging* to its *parameter space*, the body is a *value producer* and its yielded *value* *belongs* to `R`.

> [!Note]
> - Requiring `R` to be evaluated in the surrounding scope matches callable-set expressions (`(params) -> R` in [03_core_language.md](../03_core_language.md#lambdas-calls-and-callable-sets)) and guarantees that `R` is a fixed *set* independent of per-call argument values.
> - Because `result_space` of a validated result-constrained *computation* is always a *subset* of `R`, any caller immediately observes `R` as an upper bound on the call's *value-range* (and Static Chirp may still refine it further when the body yields a tighter *subset* of `R`).

---

## 3. Core language & grammar additions ([03_core_language.md](../03_core_language.md), [appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

### Inline result constraint syntax

Extend lambda literals in [appendix_b_grammar.bnf](../appendix_b_grammar.bnf#L59) with an optional `: <result-constraint-expr>` between `<signature>` and `"=>"`:

```bnf
<primary> ::= ...
            | <signature> <lambda-result-constraint> "=>" <statement>
            | <callable-params> "->" <expression>
            | <callable-params> "->"

<lambda-result-constraint> ::= ε | ":" <result-constraint-expr>
```

Where `<result-constraint-expr>` matches any `<expression>` whose outermost `<primary>` is not an unparenthesized lambda literal (`<signature> <lambda-result-constraint> "=>" <statement>`).

> [!Note]
> **Why `:` instead of `->`?**
> 1. **Consistency across Chirp:** `:` already introduces every constraint annotation (`let x : C = ...`, parameter `x : C`, struct slot `x : C`), whereas `->` constructs *callable sets* (`(x: int) -> int`).
> 2. **Zero ambiguity with higher-order callable sets:** If `->` were used on lambdas, `(a: int) -> (b: int) -> int => (b: int) => a + b` would parse the inner `(b: int) -> int => ...` as a constrained lambda and misparse the outer expression as a *callable set* whose result constraint is a lambda. With `:`, `(a: int) : (b: int) -> int => (b: int) => a + b` parses unambiguously: `:` introduces the lambda's result constraint `(b: int) -> int`, and `=>` introduces its body `(b: int) => a + b`.
> 3. **Zero ambiguity with parenthesized expressions:** Excluding unparenthesized lambdas from `<result-constraint-expr>` (which can never yield a *set* anyway, as `_lambda` does not implement `_Set`) ensures `(a: int) : (int) => 42` parses `(int)` as the result constraint rather than attempting to parse `(int) => 42` as a lambda.

### Named-function declaration shorthand

Add an optional declaration form in [appendix_b_grammar.bnf](../appendix_b_grammar.bnf#L28):

```bnf
<declaration> ::= "let" <modifiers> IDENT <constraint> "=" <expression>
                | "let" <fn-modifiers> IDENT <signature> <lambda-result-constraint> "=" <statement>

<fn-modifiers> ::= ε | "pub" | "final" | "pub" "final"
```

Semantics:

- `let <fn-modifiers> f(<params>) [: R] = <body>;` desugars identically to:
  ```chirp
  let <fn-modifiers> f = (<params>) [: R] => <body>;
  ```
- Like `let` declarations, this form requires a trailing `;` in statement lists (even when `<body>` is a `do { ... }` block).
- `mut` is excluded from `<fn-modifiers>`; mutable bindings holding callables continue to use `let mut f : ... = (...) => ...;`.

---

## 4. Static analysis additions ([05_static_analysis.md](../05_static_analysis.md))

- **Result-space bounding:** For any *computation* formed with inline result constraint `R`, once established to satisfy `R`, its *value-range* over any valid argument *subset* `P` is bounded by `body_range(P) ∩ R`.
- **Interaction with `_self` recursion ([recursion.md](recursion.md)):** When a lambda literal `(params) : R => body` references lexical `_self`, the inline result constraint supplies the *behavioral callable constraint* `C = (param_space_without_defaults) -> R` for the inductive callable proof automatically: the analyzer checks `body ∈ R` under the assumption `_self ∈ C`.
  - If `params` declares defaulted parameters and the body calls `_self` omitting some defaults, the inductive assumption covers every valid call signature admitted by `params` and its defaults (the intersection of callable sets for each subset of defaulted parameters).

---

## 5. Worked examples

> [!Note]
> All examples below are informational.

```chirp
// Previously in examples/lexer.chirp, `EscapeOutcome` had to be left off `scan_escape`
// to avoid repeating its parameter list and invariant twice:
let EscapeOutcome = Cursor ∪ LexError;

let scan_escape = (
    esc_cur: Cursor,
    lit_start: u64
    | lit_start <= esc_cur.pos
) : EscapeOutcome => do {
    // Static Chirp verifies every exit yields a value belonging to `Cursor ∪ LexError`.
    ...
};

// Higher-order lambda returning a callable set — completely unambiguous with `:`:
let make_adder = (delta: int) : ((x: int) -> int) => (x: int) : int => x + delta;

// Named-function shorthand for concise helpers:
let is_alpha(c: char) : bool = c ∈ ascii_alpha;
let pub span_len(item: Spanned) : u64 = item.span.end - item.span.start;

// Works seamlessly with `_self` recursion without repeating the parameter signature:
let sum(n: u32) : int = if (n == 0) 0 else n + _self(n - 1);
```

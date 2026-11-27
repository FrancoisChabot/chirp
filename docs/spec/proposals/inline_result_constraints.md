STATUS: READY TO GO

# Proposal: Inline Result Constraints on Lambdas

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–3, Chapter 5, and Appendix B once adopted.

An inline `: R` constrains the value a function yields on normal completion. Both forms in [Core language](../03_core_language.md#lambdas-calls-and-signatures) accept it, as in `fn(x: int): int => x * x` and `let square(x: int): int => x * x;`.

## 1. Data model impact ([01_data_model.md](../01_data_model.md))

For *sameness* of *computations*, the optional inline result *constraint* is a component. Two computations from the same *origin* with otherwise identical components compare equal if both omit it or both supply the *same* result *constraint*.

## 2. Execution model additions ([02_exec_model.md](../02_exec_model.md))

### Forming and invoking a result-constrained lambda

When a lambda literal `fn(params): R => body` is evaluated:

1. Its *parameter space* and *parameter defaults* are evaluated as usual (in declaration order, in the surrounding scope).
2. The result constraint expression `R` is evaluated once in the **surrounding scope** (after the parameter space and defaults, and before forming the *computation*). Parameter identifiers declared by `params` are NOT in scope inside `R`.
3. `R` MUST yield a *set*.
4. In Dynamic Chirp:
   - Whenever the resulting *computation* is *invoked* and completes normally, it MUST yield a *value* `v` (completing normally without a *value* is an **error**), and `v` MUST *belong* to `R` (with [registry stability](../02_exec_model.md#registry-stability-of-constraints) if the *trait registry* is open and the result is committed to a persistent context; the checked result itself MUST hold in `R_return`).
   - If the *invocation* diverges or **panics**, that outcome propagates unchanged.
5. In Static Chirp:
   - The analyzer MUST establish at formation time that the *computation* *belongs* to the *signature* constructed by `_make_signature(input=P, result=R)`, where `P` is the parameter space. That is, for every valid argument *belonging* to its *parameter space*, the body is a *value producer* and its yielded *value* *belongs* to `R`.

> [!Note]
> - Requiring `R` to be evaluated in the surrounding scope matches signature expressions (`sig(params -> R)` in [03_core_language.md](../03_core_language.md#lambdas-calls-and-signatures)) and guarantees that `R` is a fixed *set* independent of per-call argument values.
> - Because `result_space` of a validated result-constrained *computation* is always a *subset* of `R`, any caller immediately observes `R` as an upper bound on the call's *value-range* (and Static Chirp may still refine it further when the body yields a tighter *subset* of `R`).

---

## 3. Core language & grammar additions ([03_core_language.md](../03_core_language.md), [appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

Insert an optional result constraint after the parameter list in both forms:

```bnf
<opt-result-constraint> ::= ε | ":" <result-constraint-expr>
<lambda-literal> ::= "fn" <parameter-list> <opt-result-constraint> "=>" <statement>
<named-function> ::= "let" <fn-modifiers> IDENT <parameter-list> <opt-result-constraint> "=>" <statement>
```

Where `<result-constraint-expr>` matches any `<expression>` containing no unparenthesized `<lambda-literal>`, so `: R` parses unambiguously before `=>` (and before control bodies when combined with [brace_control_flow_and_fn_bodies.md](brace_control_flow_and_fn_bodies.md)) without right-edge `=>` collisions (such as `: ==fn(y) => 1 => ...`).

The named declaration `let f(params): R => body;` expands to `let f = fn(params): R => body;` with the same modifiers.

## 4. Static analysis additions ([05_static_analysis.md](../05_static_analysis.md))

- **Result-space bounding:** For any *computation* formed with inline result constraint `R`, once established to satisfy `R`, its *value-range* over any valid argument *subset* `P` is bounded by `body_range(P) ∩ R`.
- **Interaction with `rec { ... }` recursion ([recursion.md](recursion.md)):** When a `_lambda` entry in a `rec { ... }` group omits an explicit `: C` *constraint* and uses a lambda literal `fn(params): R => body`, the inline result constraint supplies the entry's *behavioral callable constraint* `C = _make_signature(input=P, result=R)` for its parameter space `P`. For the inductive proof, the analyzer checks `body ∈ R` under the group's inductive assumption that the entry's knot *belongs* to `C`.
  - If `params` declares defaulted parameters and calls within the group omit some defaults, the inductive assumption covers every valid call signature admitted by `params` and its defaults (the intersection of signatures for each subset of defaulted parameters).

---

## 5. Worked examples

> [!Note]
> All examples below are informational.

```chirp
// Previously in examples/lexer.chirp, `EscapeOutcome` had to be left off `scan_escape`
// to avoid repeating its parameter list and invariant twice:
let EscapeOutcome = Cursor ∪ LexError;

let scan_escape(
    esc_cur: Cursor,
    lit_start: Cursor
    | lit_start.src == esc_cur.src && lit_start <= esc_cur
) : EscapeOutcome => do {
    // Static Chirp verifies every exit yields a value belonging to `Cursor ∪ LexError`.
    ...
};

// A function that returns an integer-valued lambda.
let make_adder(delta: int): sig(x: int -> int) => fn(x: int): int => x + delta;

// Named-function shorthand for concise helpers:
let is_alpha(c: char): bool => c ∈ ascii_alpha;
let pub span_len(item: Spanned): u64 => item.span.end - item.span.start;

// Works seamlessly with `rec { ... }` recursion without repeating the parameter signature:
let sum = rec {
    sum = fn(n: u32): int => if (n == 0) 0 else n + sum(n - 1),
}.sum;
```

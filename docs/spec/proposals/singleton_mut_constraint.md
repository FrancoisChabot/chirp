STATUS: Draft (depends on diagnostic warnings)

# Proposal: Diagnostic for Mutable Bindings with Singleton Constraints

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate with [bindings and constraints](../02_exec_model.md#bindings-and-constraints) and [Diagnostic warnings](warnings.md).

## Adoption dependencies

[Diagnostic warnings](warnings.md) is a prerequisite for this proposal. It supplies the shared lexical-analysis, registry-stability, and deduplication rules, `_expect_warning`, and `chirp-run-report/v4`.

[Dynamic Value-Ranges and Runtime Proofs](dynamic_value_ranges_and_proofs.md#inferring-a-mutable-bindings-constraint) supplies the rule for the constraint that an unannotated mutable binding uses.

## 1. Scope

Dynamic and Static Chirp MAY emit a warning (`singleton-mut-constraint`) when a reachable *mutable* `let` declaration omits an explicit *constraint* annotation (`let mut x = expr;`) and the inferred binding *constraint* is provably a singleton *set* (non-empty and *coextensive* with `{v}` for some *value* `v`).

- If [value_updates_and_destructuring.md](value_updates_and_destructuring.md) is adopted, the same rule applies to any unannotated `mut` item in a destructuring `let` declaration whose projected field, member, or symbol has a singleton lexical *value-range*.
- Declarations that supply an explicit *constraint* annotation (including explicit singletons such as `let mut x: {0} = 0;`) and *immutable* declarations (`let x = 0;`) MUST NOT trigger this warning.
- Emitting or omitting the warning leaves program validity, evaluation, and results governed by the ordinary rules for `let mut` declarations.

> [!Note]
> A scalar literal retains its singleton range. The warning can catch accidental `let mut i = 0;` or `let mut closed = false;` declarations at the binding site.

## 2. Establishing a singleton value-range

Use the shared lexical-scope, registry-stability, and per-span deduplication rules in [Diagnostic warnings](warnings.md#2-shared-analysis-and-deduplication-rules).

- Test the inferred binding *constraint* for coextensiveness with a singleton. A narrower estimate of the initializer's possible results does not establish that the binding's constraint is a singleton.
- Omit the warning for a statically unreachable declaration or an initializer that cannot yield a value.
- During staging, the singleton proof MUST hold in every *permitted extension* of the *trait registry*, accounting for any registry mutations performed while evaluating the initializer. After freezing, proofs use the frozen registry. See [registry stability](../02_exec_model.md#registry-stability-of-constraints).
- If the proof is inconclusive, omit the warning.

## 3. Worked examples

```chirp
let TokenKind = enum { Let, Eof };

// Warns (`singleton-mut-constraint`):
let mut i = 0;              // inferred constraint `{0}`
let mut closed = false;     // inferred constraint `{false}`
let mut s = "";             // inferred constraint `{""}`
let mut k = TokenKind.Eof;  // inferred constraint `{TokenKind.Eof}`

let narrow_copy(x: int) {
    if (x == 0) {
        let mut y = x;      // warns: flow-refined lexical constraint of `x` is `{0}`
    }
}

// Does NOT warn:
let mut i_u32: u32 = 0;         // explicit constraint supplied
let mut closed_b: bool = false; // explicit constraint supplied
let mut pinned: {0} = 0;        // explicit singleton constraint (intentional)
let immutable_zero = 0;         // immutable binding

let copy_param(n: int) {
    let mut cur = n;            // non-singleton constraint `int`
}

let poly(x) {
    let mut m = x;              // `_any` in lexical scope
}
poly(0);                        // call-site specialization does not trigger a warning

let branchy(ok: bool) {
    let mut x = if (ok) { 0 } else { 1 }; // `{0, 1}` is not a singleton
}

let unreachable_or_diverging(abort: sig(-> {})) {
    let mut dead = abort();     // empty value-range `{}`, not a singleton
}
```

## 4. Diagnostic wording and evaluation

The warning explains that the unannotated `let mut` *binding* inferred a singleton *constraint* and cannot be reassigned to any other *value*, and MAY suggest supplying an explicit *constraint* annotation (such as `let mut i: u32 = 0;`).

As with all warnings under [Diagnostic warnings](warnings.md), emitting the warning does not alter evaluation, *side-effects*, divergence, **panic**, or **error** behavior. The initializer still executes normally, and any subsequent reassignment is still checked against the inferred singleton *constraint* under the ordinary rules.

## 5. Implementation testing

Warning reporting, `_expect_warning`, `chirp-run-report/v4`, and per-span deduplication are specified in [Diagnostic warnings](warnings.md).

Use `singleton-mut-constraint` for the warnings in this proposal. In the in-tree implementation suite:

- Include positive fixtures covering an integer literal (`let mut i = 0;`), `false` (`let mut closed = false;`), a string or character literal, an *enum-value* (`let mut k = TokenKind.Eof;`), and a flow-refined binding (`if (x == 0) { let mut y = x; }`), verifying both the warning and that reassigning a different *value* triggers an **error** while reassigning the same *value* succeeds.
- Verify warning absence at the report level for explicit *constraint* annotations (`let mut i: u32 = 0;`, `let mut x: {0} = 0;`), *immutable* declarations (`let x = 0;`), non-singleton parameter or branch *constraints*, call-site specialization (`poly(0)`), invocation-specific captures, and unreachable or diverging (`{}`) initializers.
- Verify that repeated evaluation of a single unannotated `let mut` site (such as inside a loop or repeated function call) produces at most one `singleton-mut-constraint` warning per run.
- These implementation tests exercise warning emission when enabled. Language conformance permits implementations to omit the warning.

```chirp
_expect_warning("singleton-mut-constraint");
let mut count = 0;
count = 0; // valid: 0 ∈ {0}
```

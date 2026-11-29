STATUS: Draft

# Proposal for Using Checked Promises in Dynamic Validation

## Problem

Dynamic Chirp can check a concrete argument against a predicate set. Admitting a callable to a signature can require a proof over every argument the signature admits. For example, a callback accepting `byte = { n: int | 0 <= n && n <= 255 }` can accept every `u8`. The proposed minimum runtime proofs cover the built-in range, and proving equivalence to the predicate is optional. If the interpreter can establish neither belonging nor non-belonging, the signature check raises an **error**. Deferring public set comparisons leaves this proof requirement in place. [Establishing facts](../spec/02_exec_model.md#establishing-facts) · [Minimum runtime proofs](dynamic_runtime_proofs.md#minimum-runtime-proofs) · [Public set comparisons](defer_public_set_comparisons.md#proposed-v01-scope)

## Checked callback adapters

A caller can express the intended interface with an adapter that accepts `u8` and checks the wrapped callable's narrower or harder-to-establish constraint for each actual argument.

```chirp
let byte = { n: int | 0 <= n && n <= 255 };
let increment(n: byte): int => n + 1;

let increment_byte(n: u8): int {
    _promise(n ∈ byte);
    increment(n=n)
}

let cb: fn((n: u8) -> int) = increment_byte;
cb(n=7); // 8
```

The proposed minimum proofs admit `increment_byte` using its declared parameter and result constraints. The promise runs on each invocation. If `byte` later excludes `7`, `cb(n=7)` raises a **panic** at the promise before invoking `increment`. If the belonging test itself diverges, **panics**, or raises an **error**, that outcome propagates. The signature guarantees the result on normal completion and permits a **panic**. A promise around `increment ∈ fn((n: u8) -> int)` would still have to evaluate the signature test before the promise could act on its Boolean result. [Signatures](../spec/01_data_model.md#signatures) · [Promises and panics](../spec/05_static_analysis.md#promises-and-panics)

## Proposed Dynamic rule

The initial proof floor covers a direct call to the bootstrap `_promise` intrinsic whose Boolean argument is a positive belonging expression `v ∈ S`, optionally parenthesized.

1. Evaluate the call and its argument in the ordinary order, evaluating each operand of `∈` once. On normal completion of `_promise`, establish that the exact candidate value passed the test against the exact set value in the registry state of that test. A bare Boolean, such as a binding holding `true`, carries no required evidence about how it was computed.
2. Use the fact for subsequent validation of binding initializers, assignments, and supplied callable argument fields reached in the same activation within the enclosing block or a nested block. When validation would repeat that exact belonging test in the same registry state, it MUST accept the earlier successful test as evidence that the repeated test completes normally with `true`. Argument validation at a call site can use the caller's facts. A callee body starts with the facts its own argument validation establishes under the ordinary invocation rules.
3. Reuse the fact only when validation checks the same candidate against the same set. The fact refers to the values evaluated by the promise, so after reassignment validation must use the current values to determine whether the fact applies. Leaving the enclosing block or changing the trait registry ends the required scope of reuse. Closures capture their values under the ordinary rules.
4. Perform the remaining checks under the existing rules, including argument placement, defaults, whole-record predicates, and registry stability. A successful test gives evidence for the registry state in which it ran. A commitment that must hold across permitted registry extensions still needs the usual stability proof. [Invocation](../spec/02_exec_model.md#invocation) · [Registry stability](../spec/02_exec_model.md#registry-stability-of-constraints)

An implementation can retain the tested values and the registry revision in the current activation. The validator looks up the fact after evaluating the initializer, assignment expression, or call arguments, since those expressions can change which values or registry state reach validation.

> [!Note]
> The initial proof floor intentionally covers only a single direct positive belonging test `_promise(v ∈ S)`. Callers checking multiple constraints (such as `a ∈ A` and `b ∈ B`) can issue separate `_promise(...)` calls; compound Boolean predicates remain outside the v0.1 floor.

## Adoption

Adopt alongside the signature proof floor in [Dynamic Runtime Proofs](dynamic_runtime_proofs.md#minimum-runtime-proofs). Add the Dynamic rule to [Establishing facts](../spec/02_exec_model.md#establishing-facts), document the adapter in the guide, and wire successful promise checks into the interpreter's validation paths.

Cover successful adapter admission and invocation, a rejected argument that **panics** at the promise before forwarding, and reuse of a successful test during validation. Cover reassignment of either operand, a registry change between the promise and validation, and a successful current-state test whose use in a persistent binding still fails the stability check.

## Dependencies

- **Upstream:**
  - [Dynamic Runtime Proofs](dynamic_runtime_proofs.md) — supplies the signature proof floor that admits checked callback adapters.
  - [Defer Public Set Comparisons](defer_public_set_comparisons.md) — removes public `⊆`/`⊂`/`_coextensive` while keeping internal proof requirements that checked callback adapters bridge.
- **Downstream:** None.

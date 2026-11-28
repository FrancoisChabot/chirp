STATUS: Draft

# Proposal: User-Triggered Panic Primitive

> [!Note]
> This is a placeholder proposal recording an open specification gap. The primitive signature and analysis rules remain open.

## Problem

[00_introduction.md](../spec/00_introduction.md#errors) distinguishes **error** (runtime trap in Dynamic Chirp; compilation failure in Static Chirp) from **panic** (runtime trap in Dynamic Chirp; abnormal program termination in Static Chirp). Furthermore, [Value producers](../spec/01_data_model.md#value-producers) explicitly notes that a *computation* that always **panics** has the empty *value-range* `{}` and counts as a *value producer* (supporting idioms like `if (c) { 12 } else { abort() }`).

However, [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) exposes no primitive for a program to trigger a **panic** directly:

- `_promise(pred)` cannot serve as a general **panic** primitive because a reachable `_promise(false)` is a Static Chirp compilation **error**, not a valid runtime **panic** ([quick_intro.md](../guide/quick_intro.md#binding-reassignment)).
- Programs currently have no way to abort on unrecoverable external failures (such as out-of-bounds I/O errors or violated runtime assertions in non-empty branches) while preserving Static Chirp soundness.

## Goals

- Expose a bootstrap **panic** primitive (such as `_panic`) that traps in Dynamic Chirp and terminates abnormally in Static Chirp.
- Give calls to `_panic` the empty *value-range* `{}`, allowing it to appear in expression contexts, `if` / `match` branches, and result-constrained lambdas without widening the surrounding *constraint*.
- Allow Static Chirp to accept reachable `_panic(...)` calls without treating them as compilation **errors**.

## Open questions

- **Signature and arguments:** What should `_panic`'s *parameter space* be—for example, `shape { message: string }` (allowing single-argument `_panic("...")`), an optional default message, or arbitrary *values* formatted for display?
- **Purity and *value-range*:** Because a **panic** terminates abnormally without modifying *bindings* or the *trait registry*, should `_panic` be classified as *pure* (allowing it inside *predicates*, *shapes*, and *pure* helpers) or impure (producing an *external side-effect* by emitting a diagnostic / terminating)? How does this interact with `_is_pure` and `_is_terminating`?
- **Relationship to `_unreachable`:** Should there also be a distinct unreachable/assumption marker (e.g. an **obligation**-bearing intrinsic that traps in Dynamic Chirp and is assumed unreachable in Static Chirp), or are `_promise(false)` (compile **error** if reachable) and `_panic(...)` (runtime termination) sufficient?
- **Testing integration:** How does user-triggered `_panic` interact with `--test`, `_expect_exit`, and `chirp-run-report` outcomes in [Diagnostic warnings](../spec/00_introduction.md#errors)?

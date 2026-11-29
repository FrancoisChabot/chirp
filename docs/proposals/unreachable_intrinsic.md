STATUS: Draft

# Proposal: Unreachable / Assumption Intrinsic (`_unreachable`)

> [!Note]
> This is a placeholder proposal recording an open design area deferred when `_panic` was adopted. Whether an **obligation**-bearing `_unreachable` intrinsic is needed alongside `_promise` and `_panic` remains open.

## Problem

Chirp currently provides two mechanisms for handling impossible or unrecoverable program states:

- `_promise(cond)` checks `cond` at runtime (raising a **panic** on `false`), establishes `cond` for subsequent reasoning, and triggers a Static Chirp compilation **error** if a reachable call is provably false.
- `_panic(message)` unconditionally raises a **panic** (runtime trap in Dynamic Chirp; abnormal termination in Static Chirp) with empty *value-range* `{}` and is accepted when reachable in Static Chirp.

Neither primitive expresses an **obligation**-bearing unreachability assumption (analogous to Rust's `unreachable_unchecked` or C++'s `std::unreachable`): a point that Dynamic Chirp traps on if reached, while Static Chirp may assume is unreachable (with undefined behavior if violated) to eliminate runtime checks in performance-critical low-level code.

## Goals

- Decide whether Dynamic/Static Chirp needs an **obligation**-bearing `_unreachable()` intrinsic in addition to `_promise(...)` and `_panic(...)`.
- If adopted, specify its *parameter space*, *value-range* (`{}`), *purity* and termination classification, and Dynamic Chirp vs. Static Chirp enforcement rules.

## Open questions

- **Need vs. safety:** Are `_promise(...)` (with static optimization when proven true) and `_panic(...)` sufficient for v0.1, or are there concrete low-level / FFI / compiled-runtime patterns that require an unchecked **obligation**-bearing `_unreachable`?
- **Trap classification in Dynamic Chirp:** If `_unreachable()` is reached in Dynamic Chirp, should it trap as an **obligation** violation (exit code / report category matching other **obligations**) or as a **panic**?
- **Static Chirp behavior when provably reachable:** If Static Chirp can prove a call to `_unreachable()` is reachable, should that be a compilation **error** (matching `_promise(false)`) or allowed as an unchecked assumption?

## Dependencies

- **Upstream:** None.
- **Downstream:** None.

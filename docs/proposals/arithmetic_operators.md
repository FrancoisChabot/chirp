STATUS: Draft

# Proposal: Complete Arithmetic Operators (`*`, `/`, `%`, and Unary `-`)

> [!Note]
> This is a placeholder proposal recording an open specification gap. The trait design and edge-case semantics remain open.

## Problem

[Addition and subtraction](../spec/03_core_language.md#addition-and-subtraction) specifies binary `+` and `-` via `_Add` and `_Sub`, and [Value-Oriented State Updates](value_updates_and_destructuring.md) references `*=`, `/=`, and `%=`. However, `*`, `/`, `%`, and unary `-` have no specification in [03_core_language.md](../spec/03_core_language.md) or [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp):

- It is unspecified whether `*`, `/`, `%`, and unary `-` dispatch through built-in *traits* (parallel to `_Add` and `_Sub`) or operate solely on `int`.
- The failure mode for division or remainder by `0` is unspecified—specifically whether it is an **error** (requiring Static Chirp to prove non-zero divisors such as `int \ {0}`) or a **panic**.
- The rounding and sign behavior of `/` and `%` on negative integers (truncating toward zero vs. Euclidean / floor division) is unspecified.

## Goals

- Provide complete, unambiguous runtime and Static Chirp specifications for unary `-` and binary `*`, `/`, and `%`.
- Align arithmetic operator dispatch, *purity*, *sameness* **obligations**, and *value-range* precision with `+` and `-` in [03_core_language.md](../spec/03_core_language.md) and [04_bootstrapped_environment.md](../spec/04_bootstrapped_environment.md).
- Ensure `safe_div(num: int, den: int \ {0})` works cleanly in both Dynamic and Static Chirp.

## Open questions

- **Trait-backed vs. `int`-only:** Should `*`, `/`, `%`, and unary `-` have corresponding built-in *traits* (`_Mul`, `_Div`, `_Rem`, `_Neg`) in `00_fundamental.chirp` with `rhs_domain` (analogous to `_Add` / `_Sub`), or should any subset be `int`-specific?
- **Division and remainder by zero:** Should dividing or taking remainder by `0` be an **error** (so Static Chirp rejects unguarded `a / b` unless `0 ∉ b`'s *constraint*, matching `safe_div` in [quick_intro.md](../guide/quick_intro.md)) or a **panic**? If `rhs_domain` excludes `{0}` (e.g. `int \ {0}` on `int`'s `_Div` / `_Rem` *implementation*), does argument validation against `rhs_domain` naturally make division by zero an **error**?
- **Negative integer division and remainder:** Should `/` and `%` on `int` use truncating division (`-7 / 3 == -2`, `-7 % 3 == -1`), floor division (`-7 / 3 == -3`, `-7 % 3 == 2`), or Euclidean division (`0 <= r < |d|`)?
- **Unary `-` precedence and literal interaction:** Confirm how unary `-` interacts with integer literals and prefix operators (such as `>=-1` vs. `-x * y`).

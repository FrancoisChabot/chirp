STATUS: ADOPTED

# Proposal: Complete Arithmetic Operators (`*`, `/`, `%`, and Unary `-`)

> [!Note]
> This proposal has been adopted into [Boolean and arithmetic operators](../spec/03_core_language.md#boolean-and-arithmetic-operators), [Arithmetic protocols](../spec/04_bootstrapped_environment.md#arithmetic-protocols), [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp), and the interpreter. It requires no grammar changes to [Appendix B](../spec/appendix_b_grammar.bnf).

## Motivation

[Addition and subtraction](../spec/03_core_language.md#addition-and-subtraction) specifies binary `+` and `-` via the `_Add` and `_Sub` *traits*, and [Appendix B](../spec/appendix_b_grammar.bnf) already includes `*`, `/`, `%`, unary `-`, and compound assignments `*=`, `/=`, and `%=`. However, `*`, `/`, `%`, and unary `-` have no normative specification in [03_core_language.md](../spec/03_core_language.md) or [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp), leaving their dispatch model, division-by-zero failure mode, negative division semantics, and *value-range* precision unspecified.

This proposal completes the arithmetic operator family by:

- Dispatching `*`, `/`, `%`, and unary `-` through built-in *traits* (`_Mul`, `_Div`, `_Rem`, `_Neg`) symmetrical to `_Add` and `_Sub`.
- Making division and remainder by `0` an **error** via `rhs_domain = int \ {0}`, so Static Chirp requires proving divisors are non-zero (supporting `safe_div(num: int, den: int \ {0}) => num / den`).
- Specifying truncation toward zero for integer `/` and `%`.
- Confirming unary `-` precedence and its interaction with integer literals and prefix comparison *sets*.

## Arithmetic traits and protocols

### Binary arithmetic traits (`_Mul`, `_Div`, `_Rem`)

The *multiply trait* (`_Mul`), *divide trait* (`_Div`), and *remainder trait* (`_Rem`) equip an implementing *nature* `Self` with binary `*`, `/`, and `%` operations supporting homogeneous or heterogeneous right-hand operands, mirroring `_Add` and `_Sub`:

- An *implementation* of the *multiply trait* supplies:
  - `rhs_domain`, which MUST be a *set*.
  - `mul`, which MUST be a *pure* *callable* that *belongs* to `sig(self: Self, rhs: rhs_domain -> _any)`.
- An *implementation* of the *divide trait* supplies:
  - `rhs_domain`, which MUST be a *set*.
  - `div`, which MUST be a *pure* *callable* that *belongs* to `sig(self: Self, rhs: rhs_domain -> _any)`.
- An *implementation* of the *remainder trait* supplies:
  - `rhs_domain`, which MUST be a *set*.
  - `rem`, which MUST be a *pure* *callable* that *belongs* to `sig(self: Self, rhs: rhs_domain -> _any)`.
- Each *implementation* of `_Mul`, `_Div`, or `_Rem` has the **obligation** that its operation (`mul`, `div`, or `rem`) respects *sameness* in both `self` and `rhs`.

### Unary negation trait (`_Neg`)

The *negate trait* (`_Neg`) equips an implementing *nature* `Self` with unary `-`:

- An *implementation* of the *negate trait* supplies:
  - `neg`, which MUST be a *pure* *callable* that *belongs* to `sig(self: Self -> _any)`.
- An *implementation* of `_Neg` has the **obligation** that `neg` respects *sameness* in `self`.

## Evaluation rules

### Binary `*`, `/`, and `%`

Evaluating `lhs * rhs` (and symmetrically `lhs / rhs` or `lhs % rhs`):

1. Evaluate `lhs` (yielding `a`), then `rhs` (yielding `b`), each in a value context.
2. Let `N` be `a`'s intrinsic *nature*. `N` MUST *implement* the *multiply trait* (respectively *divide trait* or *remainder trait*).
3. Let `impl` be `N`'s *implementation* of that *trait*.
4. *Invoke* `impl.mul` (respectively `impl.div` or `impl.rem`) with `{self = a, rhs = b}` (which MUST *belong* to its *parameter space*), and yield its resulting *value*.

### Unary `-`

Evaluating `-expr`:

1. Evaluate `expr` in a value context, yielding `a`.
2. Let `N` be `a`'s intrinsic *nature*. `N` MUST *implement* the *negate trait*.
3. Let `impl` be `N`'s *implementation* of the *negate trait*.
4. *Invoke* `impl.neg` with `{self = a}` (which MUST *belong* to its *parameter space*), and yield its resulting *value*.

### Compound assignment (`*=`, `/=`, `%=`)

Compound assignments `target *= rhs`, `target /= rhs`, and `target %= rhs` follow the same evaluation and reassignment rules as `+=` and `-=`, dispatching the binary operation through `_Mul`, `_Div`, or `_Rem` and checking the resulting *value* against `target`'s *constraint*.

## Standard `int` implementations

Integers (`int`) *implement* all four *traits* in the bootstrapped environment:

- **`_Mul` on `int`:** `rhs_domain = int`, exact mathematical multiplication.
- **`_Div` on `int`:** `rhs_domain = int \ {0}`, exact integer division **truncating toward zero**.
- **`_Rem` on `int`:** `rhs_domain = int \ {0}`, exact integer remainder consistent with truncating division toward zero. For any `a ∈ int` and `b ∈ int \ {0}`:
  - `a == (a / b) * b + (a % b)`
  - `0 ≤ |a % b| < |b|`
  - `a % b` is `0` or has the same sign as `a`.
- **`_Neg` on `int`:** exact mathematical negation (`-0 == 0`).

```chirp
-7 / 3 == -2;   // true (truncates toward zero)
-7 % 3 == -1;   // true (remainder takes sign of dividend)
 7 / -3 == -2;  // true
 7 % -3 == 1;   // true
-7 / -3 == 2;   // true
-7 % -3 == -1;  // true

let safe_div(num: int, den: int \ {0}) => num / den;
```

### Division and remainder by zero

Because `int`'s `_Div` and `_Rem` *implementations* declare `rhs_domain = int \ {0}`, evaluating `a / 0` or `a % 0` fails argument admission against the *parameter space* of `div` / `rem` and is therefore an **error**:

- In Dynamic Chirp, dividing or taking remainder by `0` traps at runtime.
- In Static Chirp, `a / b` and `a % b` on `int` require establishing that `b`'s flow-refined *constraint* is a subset of `int \ {0}` (for example, via a parameter *constraint* `den: int \ {0}`, a range `1..=10`, or a guard `if (b != 0) { a / b }`).

## Precedence and literal interaction

[Appendix B](../spec/appendix_b_grammar.bnf) already specifies the precedence and associativity of these operators, which this proposal confirms normatively:

- `<product>` (`*`, `/`, `%`) is left-associative and binds tighter than `<sum>` (`+`, `-`).
- `<prefix>` (`-`, alongside `~`, `!`, `@`, `*`, and `<comparison-prefix>`) is right-recursive and binds tighter than `<product>`.
- Negative integer expressions such as `-1` parse as unary `-` applied to the integer literal `1` (with *value-range* `{-1}`).
- `-x * y` groups as `(-x) * y`, `--x` groups as `-(-x)`, and prefix comparison *sets* such as `>=-1` and `< -x` group as `>= (-1)` and `< (-x)`.

## Bootstrap bindings and registration

In [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp), expose the four *traits*, register them with the interpreter, and register their `int` *implementations*:

```chirp
let int_mul = _import(key="math.int_mul", format="__chirp_boot");
let int_div = _import(key="math.int_div", format="__chirp_boot");
let int_rem = _import(key="math.int_rem", format="__chirp_boot");
let int_neg = _import(key="math.int_neg", format="__chirp_boot");

let pub _Mul = _make_trait(fn(Self: _nature) => struct {
    rhs_domain: _Set,
    mul:        _pure_fn ∩ _Callable,
    | mul ∈ sig(self: Self, rhs: rhs_domain -> _any)
});

let pub _Div = _make_trait(fn(Self: _nature) => struct {
    rhs_domain: _Set,
    div:        _pure_fn ∩ _Callable,
    | div ∈ sig(self: Self, rhs: rhs_domain -> _any)
});

let pub _Rem = _make_trait(fn(Self: _nature) => struct {
    rhs_domain: _Set,
    rem:        _pure_fn ∩ _Callable,
    | rem ∈ sig(self: Self, rhs: rhs_domain -> _any)
});

let pub _Neg = _make_trait(fn(Self: _nature) => struct {
    neg: _pure_fn ∩ _Callable,
    | neg ∈ sig(self: Self -> _any)
});

_implement(trait=_Mul, on=int, impl=_interface_of(_Mul)(int)(rhs_domain = int,       mul = int_mul));
_implement(trait=_Div, on=int, impl=_interface_of(_Div)(int)(rhs_domain = int \ {0}, div = int_div));
_implement(trait=_Rem, on=int, impl=_interface_of(_Rem)(int)(rhs_domain = int \ {0}, rem = int_rem));
_implement(trait=_Neg, on=int, impl=_interface_of(_Neg)(int)(                        neg = int_neg));

register(key="traits.mul", value=_Mul);
register(key="traits.div", value=_Div);
register(key="traits.rem", value=_Rem);
register(key="traits.neg", value=_Neg);
```

> [!Note]
> Like `_Add` and `_Sub`, `_Mul`, `_Div`, `_Rem`, and `_Neg` remain open during staging so user-defined *natures* (such as vectors, matrices, or durations) can register *implementations*.

## *Value-range* precision

When analyzing built-in `int` operations in *result spaces* and *value-range* inference:

- **Unary `-`:** Negates singletons (`{a}` -> `{-a}`), bounded ranges (`a..=b` -> `(-b)..=(-a)`), and one-sided ranges (`>=a` -> `<= -a`, `<=b` -> `>= -b`).
- **Binary `*`:** Multiplies singletons and bounded integer ranges `[a, b] * [c, d]` to `[min(ac, ad, bc, bd), max(ac, ad, bc, bd)]`.
- **Binary `/`:** On singletons `{a} / {b}` with `b != 0`, yields `{a / b}`. On bounded ranges `[a, b]` and `[c, d]` where `0 ∉ [c, d]`, yields `[min(a/c, a/d, b/c, b/d), max(a/c, a/d, b/c, b/d)]` under truncating division.
- **Binary `%`:** On singletons `{a} % {b}` with `b != 0`, yields `{a % b}`. On bounded `rhs` `[c, d]` with `0 ∉ [c, d]` and `M = max(|c|, |d|) - 1`, yields `0..=M` when `lhs ⊆ >=0`, `(-M)..=0` when `lhs ⊆ <=0`, and `(-M)..=M` otherwise.
- In all other `int` cases (unbounded or general *sets*), the *value-range* conservatively yields `int`.

## Implementation testing

- Verify `int` `*`, `/`, `%`, and unary `-` on positive, negative, zero, and arbitrary-precision integers, including all sign combinations for truncating `/` and `%` (`-7 / 3 == -2`, `-7 % 3 == -1`, `7 / -3 == -2`, `7 % -3 == 1`, `-7 / -3 == 2`, `-7 % -3 == -1`, `-0 == 0`).
- Verify `a / 0` and `a % 0` trap as **errors** in Dynamic Chirp, and `safe_div(num: int, den: int \ {0}) => num / den` succeeds for non-zero divisors and traps for `0`.
- Verify custom *struct* *implementations* of `_Mul`, `_Div`, `_Rem`, and `_Neg` (including heterogeneous `rhs_domain` such as `Vec2 * int -> Vec2`) dispatch properly via `*`, `/`, `%`, unary `-`, and compound assignments `*=`, `/=`, `%=`.
- Verify **errors** when the left/unary operand's *nature* does not *implement* the corresponding *trait*, or when `rhs` does not *belong* to `rhs_domain`.
- Verify precedence and literal interaction: `-x * y == (-x) * y`, `--x == x`, `-1 ∈ >=-1`, and `>=-1` matches `-1` and `0` while rejecting `-2`.
- Verify `_is_pure` and *value-range* propagation for unary `-`, `*`, `/`, and `%` (including `int` range tightening and signature belonging checks).

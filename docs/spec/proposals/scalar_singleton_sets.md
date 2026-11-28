STATUS: Draft (Stage 1 depends on permanent trait exclusion; Stage 2 is a follow-on)

# Proposal: Scalar Singleton Shorthand in Set-Building Positions

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–5 and Appendix B once adopted.
>
> **Staged adoption plan:**
> - **Stage 1 (Scalar literals only):** Syntactic desugaring of direct integer (including signed integer), character, and string literals to singleton *enumerated sets* `{lit}` in eligible set-building and *constraint* positions. Set tests and ordinary call arguments retain their existing operand rules.
> - **Stage 2 (Scalar values follow-on):** Once Stage 1 is adopted, Stage 2 spins off into a standalone proposal for review, generalizing the same set-building positions from scalar *literals* to *values* of the built-in scalar *natures* (`int`, `char`, `string`, `bool`) while preserving strictness on `∈`, `∉`, `⊆`, `⊂`, and `_Set`.

---

## Adoption dependencies

[Permanent trait exclusion](trait_exclusion.md#built-in-scalar-exclusions) is a prerequisite for Stage 1. It permanently excludes `_Set` for `int`, `char`, `string`, and `bool`. Existing programs that register `_Set` on these *natures* encounter an **error** at registration once the prerequisite is adopted.

After that prerequisite, shorthand in composed sets and existing constraint annotations can be adopted independently. Each of the following positions becomes eligible when its underlying construct is adopted.

| Position | Required proposal |
| --- | --- |
| Bare set-based `match` selector | [Structural label sets and set-based matching](label_sets_and_match.md#match-selectors) |
| `@` operand | [Dereference sets](dereference_and_iterators.md#dereference-sets) |
| Inline result constraint on a lambda or named function | Adopted in [Core language](../03_core_language.md#lambdas-calls-and-signatures) |
| Constrained `do` block | [Early exits and constrained `do` blocks](early_exits_and_constrained_blocks.md) |

## Motivation

Set-based matching and dereference sets both require *sets* as inputs. Everyday dispatch and set algebra frequently need singleton sets built from literal values.

```chirp
// Without this proposal:
let safe_div(num: int, den: int \ {0}) => num / den;

let classify(ch: char) => match (ch) {
    =='(' => TokenKind.LParen,
    ==')' => TokenKind.RParen,
    _any  => TokenKind.Other,
};

let at_close_brace = cur ∈ @{'}'};
```

With the relevant dependencies and Stage 1 adopted, these become:

```chirp
let safe_div(num: int, den: int \ 0) => num / den;

let classify(ch: char) => match (ch) {
    '('  => TokenKind.LParen,
    ')'  => TokenKind.RParen,
    _any => TokenKind.Other,
};

let at_close_brace = cur ∈ @'}';
```

Set-testing operators still require set operands. For example, `1 ∈ 1` and `x ∈ count` with `count: int` are **errors**.

---

# Stage 1: Scalar Literal Singletons

## 1. Eligible scalar literals ([03_core_language.md](../03_core_language.md), [appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

A *scalar literal* is an expression in one of the following forms:

- an `INTEGER` literal (e.g., `0`, `42`),
- a signed integer literal formed by a prefix `"-"` whose entire operand is a bare `INTEGER` token (e.g., `-1`, `-128`),
- a `CHAR` literal (e.g., `'a'`, `'}'`), or
- a `STRING` literal (e.g., `"let"`).

The lexer continues to emit `"-"` and `INTEGER` as separate tokens. In [Appendix B](../appendix_b_grammar.bnf), classify a `"-" <prefix>` whose operand consists solely of `INTEGER` as one signed integer literal. Use the ordinary token separation rules, so `- 1` and `-1` have the same parse. This classification applies only to prefix `"-"`. For example, `1-2` is subtraction and `1--2` subtracts the signed literal `-2`.

Determine eligibility from the complete parsed expression at the eligible position, before discarding grouping. Compound, parenthesized, identifier, and postfix expressions retain their ordinary meaning. For example, `1 + 2`, `(0)`, `-(1)`, `--1`, and `"ab"[0]` are ineligible. The names `true` and `false` are `final` bindings supplied by [the bootstrap](../../../lib/chirp/boot/00_fundamental.chirp).

## 2. Eligible positions and desugaring ([03_core_language.md](../03_core_language.md))

A *scalar literal* `L` that forms the entire expression in one of the following positions desugars to the singleton *enumerated set* `{L}`:

1. **Set-based `match` arm selectors** ([label_sets_and_match.md](label_sets_and_match.md)): `L => body`.
2. **Dereference-set operands (`@`)** ([dereference_and_iterators.md](dereference_and_iterators.md)): `@L`.
3. **Composed-set operands (`~`, `∪`, `∩`, `\`)**: `~L`, `L ∪ B`, `A ∪ L`, `L ∩ B`, `A ∩ L`, `L \ B`, `A \ L`.
4. **Constraint positions**:
   - Binding *constraints*: `let [mut|pub|final] x: L = expr;`
   - Parameter *constraints* in lambdas, named functions, and *signatures*: `fn(x: L) ...`, `sig(x: L -> ...)`
   - Struct slot and *shape* field *constraints*: `struct { tag: L }`, `shape { tag: L }`
   - *Predicate-set* domain *constraints*: `{ x: L | pred }`
   - Signature result *constraints*: `sig(... -> L)`
   - Inline result *constraints* on lambdas and named functions ([Core language](../03_core_language.md#lambdas-calls-and-signatures)): `fn(...): L => ...`, `let f(...): L => ...;`
   - Constrained `do` block *constraints* ([early_exits_and_constrained_blocks.md](early_exits_and_constrained_blocks.md)): `do : L { ... }`

Apply the rewrite at each eligible position independently, using the grouping and precedence of the original parse. `1 ∈ 0 ∪ 1` becomes `1 ∈ ({0} ∪ {1})` because both literals are operands of `∪`. In `~(0 ∪ 1)`, the operands of `∪` are eligible inside the group.

The rewritten expression uses the existing enumerated-set rules:

- Evaluation, *sameness*, `belongs_range`, registry stability, and Static Chirp analysis behave identically to writing `{L}` directly.
- `(int \ 0) == (int \ {0})`, `(@'/') == (@{'/'})`, and `(~0) == (~{0})` all yield `true`.
- After the trait-exclusion prerequisite, the shorthand requires only core-language and parser changes. Static Chirp analyzes the rewritten expression through the existing rules.

## 3. Explicitly excluded positions

The following positions MUST NOT desugar *scalar literals* into *sets*:

- **Belonging and non-belonging (`∈`, `∉`):** `1 ∈ 1` and `1 ∉ 1` remain **errors** because the right-hand operand MUST evaluate to a *set*.
- **Inclusion and proper inclusion (`⊆`, `⊂`):** `0 ⊆ u8` and `0 ⊂ int` remain **errors** (write `0 ∈ u8` or `{0} ⊆ u8`).
- **General expression and call-argument positions:** `let x = 0;` yields the `int` *value* `0`; `0 ∈ _Set` remains `false`; `_coextensive(left=0, right={0})` remains an **error**; `f(0)` passes the `int` *value* `0`.
- **Range bounds (`..`, `..=`) and comparison-set prefixes (`<`, `≤`, `>`, `≥`, `==`, `!=`):** These already operate on ordinary *values* and retain their existing meaning (`0..=9`, `==0`, `!=0`, `>=-1`).

> [!Note]
> - `0 ∪ 1` desugars to `{0} ∪ {1}` (a *composed set*), which is *coextensive* with `{0, 1}` (an *enumerated set*) but not the *same* *value* (`(0 ∪ 1) == {0, 1}` is `false`). Prefer `{0, 1}` when an *enumerated set* is desired.
> - In `int \ -1`, `~-1`, `@-1`, and `-1 => ...`, the signed literal directly occupies an eligible position and desugars to `{-1}`. In `int \ (-1)` and `~-(1)`, the operand retains its ordinary integer value and the set operation raises an **error**.
> - Stage 1 intentionally leaves `let slash = '/'; @slash` as an **error** (write `@{slash}`) and leaves `true`/`false` out of scope until Stage 2 is reviewed.

## 4. Worked examples (Stage 1)

> [!Note]
> All examples below are informational.

```chirp
// Set algebra and constraints:
let nonzero = int \ 0;
let except_neg_one = int \ -1;
let word_start = '_' ∪ xid_start;
let zero: 0 = 0;

// Dereference sets:
let comment_start = { it: @'/' | (it + 1) ∈ @'/' };
let at_close_brace = cur ∈ @'}';

// Set-based match:
let classify_word(word: string) : TokenKind => match (word) {
    "let"    => TokenKind.Let,
    "pub"    => TokenKind.Pub,
    "return" => TokenKind.Return,
    _any     => TokenKind.Ident,
};

let problem = match (hex_len) {
    0    => "expected a hexadecimal digit",
    >6   => "exceeds six hexadecimal digits",
    _any => "ok",
};

// Still errors (excluded positions):
// 1 ∈ 1          // error: right-hand operand of `∈` must be a set
// 0 ⊆ u8         // error: operands of `⊆` must be sets
// 1 ∈ _Set       // false (not an error; 1 is still not a set)
```

---

# Stage 2: Scalar Value Singletons (Follow-On Extension)

> [!Note]
> **Lifecycle:** After Stage 1 is adopted into the core language and interpreter, this section will become a standalone proposal (`scalar_value_singletons.md`) for dedicated review informed by experience with the literal shorthand.

## 1. Motivation for Stage 2

Stage 1 resolves the bulk of literal noise, but breaks substitution uniformity in set-building positions:

```chirp
let slash = '/';
let ok  = cur ∈ @'/';    // works in Stage 1
let bad = cur ∈ @slash;  // error in Stage 1; must write @{slash}

let ok2  = int \ 0;      // works in Stage 1
let zero = 0;
let bad2 = int \ zero;   // error in Stage 1; must write int \ {zero}
```

Stage 1 also omits `true` and `false`, because they are `final` bindings of `bool` rather than grammar literals.

## 2. Proposed semantics (for future review)

Stage 2 replaces Stage 1's purely syntactic rule with a narrow, semantic *set-coercion* rule in the **exact same set-building and constraint positions** (and with the **exact same exclusions** for `∈`, `∉`, `⊆`, `⊂`, `_coextensive`, and general `_Set` arguments):

1. **Closed scalar coercion list:** The fixed set of *coercible scalar natures* is `{int, char, string, bool}`.
2. **Evaluation in eligible positions:** Evaluate the operand expression once in a value context, yielding `v`. The permanent scalar exclusions established before Stage 1 make the first two cases disjoint across all permitted registry extensions.
   - If `v` *belongs* to `_Set`, use `v` directly.
   - Otherwise, if `_nature_of(v)` is in `{int, char, string, bool}`, lift `v` to the singleton *enumerated set* `{v}`.
   - Otherwise, trigger an **error**.

## 3. Open questions to resolve when Stage 2 spins off

1. **Bug-catching vs. referential transparency:** In Stage 1, accidentally writing `my_set \ count` (where `count: int`) is caught as an **error**; in Stage 2, it silently means `my_set \ {count}`. After using Stage 1 in practice, does the ergonomic gain of `int \ zero`, `@slash`, and `true`/`false` outweigh losing that error?
2. **Mental model of "almost-a-set":** Under Stage 2, `0 ∈ _Set` is still `false` and `fn(s: _Set)` still rejects `0`, yet `int \ 0`, `@'/'`, and `let z: zero = 0;` accept scalar *values*. Is that boundary intuitive, or does it feel surprising compared to Stage 1's simple "literal shorthand" rule?
3. **Enum values:** Structural label sets (`.Eof`) already cover *enum-value* matching and set algebra (`TokenKind \ .Eof`). Stage 2 tentatively excludes *enum-values* to keep the coercible list closed and prevent cross-enum confusion, but should confirm this after experience with `.Label`.
4. **Static Chirp mixed constraints:** Decide whether proving `C ⊆ (_Set ∪ int ∪ char ∪ string ∪ bool)` suffices, or whether the analyzer must prove either `C ⊆ _Set` or `C ⊆ (int ∪ char ∪ string ∪ bool)` individually. When `x` yields `{1, 2}`, both `{x}` and `==x` produce `{{1, 2}}`. Preserving pass-through behavior requires an explicit branch if mixed operands are rejected.

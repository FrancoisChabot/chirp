STATUS: Draft

# Proposal: Unifying Signature Syntax Under `fn((...))`

> [!Note]
> This proposal makes no changes to the data model ([01_data_model.md](../spec/01_data_model.md#signatures)) or execution model ([02_exec_model.md](../spec/02_exec_model.md)). It replaces the `sig(...)` surface form with `fn((...) [-> R])` and removes `sig` from the reserved word list.

## Motivation

- **Reclaim `sig` as an identifier:** *Computations* and *signatures* are complementary halves of the same callable abstraction. Unifying them under the existing `fn` keyword frees `sig` for ordinary user bindings, parameters, and fields.
- **Clarify parameter scope vs. result *constraint*:** In `sig(x: int, y: int | x > y -> bool)`, the input *shape*, its `| predicate` invariant, and `-> bool` sit inside one pair of parentheses. Grouping the parameters inside `fn((params) -> R)` visually separates the input *shape* from the result *constraint*, making clear that parameter names are not in scope inside `R`.
- **Self-delimited precedence:** Enclosing the entire *signature* inside `fn(...)` keeps `-> R` delimited from surrounding set algebra (`∩`, `∪`, `\`), inline result *constraints* (`: R { ... }`), and exact-value `match` arms (`->`).

## Syntax and semantics

Replace `sig(...)` with `fn((...) [-> R])`:

- **Value-producing *signature*:** `fn((params [| p]) -> R)` replaces `sig(params [| p] -> R)`.
- **Procedure *signature* (no *result constraint*):** `fn((params [| p]))` replaces `sig(params [| p])`.
- **Zero-parameter forms:** `fn(() -> R)` and `fn(())`.

Evaluation and *signature* construction semantics are unchanged from [Lambdas, calls, and signatures](../spec/03_core_language.md#lambdas-calls-and-signatures):

1. Each parameter *constraint* expression evaluates once in declaration order in the surrounding scope and MUST yield a *set*. Parameter identifiers MUST be pairwise distinct and MUST omit defaults.
2. An optional `| p` *whole-record predicate* requires at least one parameter and follows the usual *shape* capture and definition-site rules, with parameter names in scope within `p`.
3. If `-> R` is present, `R` evaluates once in the surrounding scope (parameter names are NOT in scope within `R`) and MUST yield a *set*. (`->` with no result expression is a syntax **error**.)
4. Constructing the *signature* performs no binding lookup, so bootstrap code can form *signatures* before `_signature` or `_make_signature` are bound.

### Disambiguation from lambdas

After `fn(`, one token of lookahead distinguishes a *signature* from a lambda literal:

- A lambda `<parameter-list>` begins with `)` (empty parameter list, e.g. `fn() => 1` or `fn() {}`) or `IDENT` (at least one parameter, e.g. `fn(x: int) => x`).
- A `<signature-expression>` always begins with `(` (`fn((` or `fn(()`).

Because the outer `)` closes the entire `<signature-expression>`, `fn((x: int))` cannot collide with a following `{ ... }` control body (such as `let make(): fn((x: int)) { ... }`) or a following `->` match arm.

```chirp
let callback = fn((v: u8) -> string);
let cmp      = fn((left: int, right: int | left != right) -> bool);
let report   = fn((v: int));

let ping     = fn(() -> int);
let task     = fn(());

// Set algebra needs no extra parentheses around `-> R`:
let nonzero_fn  = fn((x: int) -> int ∩ !=0);
let poly_adder  = fn((a: int) -> int) ∩ fn((a: int, b: int) -> int);

// `sig` is now a normal user identifier:
let sig = fn(x: int) => x;
let f: fn((x: int) -> int) = sig;
```

## Lexical and grammar changes

### Lexical structure ([appendix_a_lexical.md](../spec/appendix_a_lexical.md))

Remove `sig` from the reserved word table. The "Nature, shape, lambda, and signature forms" row becomes `struct`, `enum`, `shape`, `fn`. `sig` becomes an ordinary `IDENT`.

### Grammar ([appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf))

Update `<signature-expression>` to:

```bnf
<signature-expression> ::= "fn" "(" "(" <signature-input> ")" <signature-result> ")"
```

`<signature-input>`, `<signature-result>`, and `<primary>` remain unchanged.

## Interactions and migration

- **[scalar_match_arms.md](../spec/03_core_language.md#conditional-evaluation-and-iteration):** Matching a procedure *signature* by exact *sameness* with `fn((x: int)) -> body` parses unambiguously because the outer `)` closes `<signature-expression>` before `-> body`.
- **[dependent_result_constraints.md](dependent_result_constraints.md):** Any future parameter-dependent result *constraint* syntax can build directly on `fn((params) -> R)`.
- **Migration:** Existing `sig(...)` occurrences in [00_fundamental.chirp](../../lib/chirp/boot/00_fundamental.chirp) (including `let pub final _signature = _nature_of(fn(()));` and the core trait interfaces), specification documents, examples, and conformance tests update mechanically to `fn((...))`.

## Implementation testing

- Verify `fn(())`, `fn(() -> int)`, `fn((x: int))`, `fn((x: int) -> int)`, and `fn((x: int, y: int | x < y) -> bool)` construct *signatures* with the expected *sameness* and belonging behavior.
- Verify disambiguation between lambdas (`fn() => 1`, `fn() {}`, `fn(x: int) => x`) and signatures (`fn(())`, `fn(() -> int)`, `fn((x: int))`).
- Verify `fn((x: int) -> int ∩ !=0)` and `fn((x: int) -> int) ∩ fn((x: int, y: int) -> int)` parse without extra parentheses.
- Verify `let make(): fn((x: int)) { fn(x: int) {} }` parses unambiguously as a result-constrained function returning a procedure *signature*.
- Verify `sig` is accepted as a binding, parameter, and field identifier.
- Verify syntax **errors** on `fn((x: int) ->)`, `fn((x: int = 0) -> int)`, and `fn((| true) -> int)`.

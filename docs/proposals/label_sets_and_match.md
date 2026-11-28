STATUS: ADOPTED (Stage 1; Stage 2 is a follow-on)

# Proposal: Label Sets and Set-Based Matching

> [!Note]
> Stage 1 of this proposal has been adopted into the core language, grammar, static analysis outline, and interpreter. Stage 2 remains a follow-on extension. Every `match` selector denotes a *set*. A label such as `.red` supplies a reusable *set* expression. [Comparison sets](../spec/03_core_language.md#comparison-sets) supply additional selectors, such as `==colors.red` and `<0`. Exact-value matching also works with the existing `{v}` syntax.
>
> **Staged adoption plan:**
> - **Stage 1 (Enum label sets and set-based `match`):** Introduces `.L` *label sets* matching *enum-values* with symbol `L`, and unifies `match` arm selectors so every selector is a *set* expression (removing the `:` prefix).
> - **Stage 2 (Record and struct label matching follow-on):** Once Stage 1 is adopted, Stage 2 may spin off into a standalone proposal extending `.L` to also match *records* and *struct-values* possessing field/member `L`, if experience shows it is preferable to matching with *struct-definitions* or `shape { L: _any }`.

---

# Stage 1: Enum Label Sets and Set-Based Matching

## Label sets

Add `"." IDENT` as a `<primary>` expression in [Appendix B](../spec/appendix_b_grammar.bnf). Existing lexical rules distinguish `.` from `..` and `..=` by longest match. In `colors.red`, the dot following the receiver retains its postfix meaning. In `.red`, the identifier supplies the label directly, without a binding lookup.

A *label set* has a distinct built-in *nature* implementing the *set trait*. A *value* *belongs* to `.L` if and only if it is an *enum-value* with symbol `L`. The test examines immutable structure and always completes with a Boolean. Its answer and the answer for `~.L` are stable across *permitted extensions* of the *trait registry*. Two *label sets* are the *same* if and only if their identifiers are the same under the lexical identifier rules.

For an *enum-definition* `E` declaring `L`, exactly one *value* of `E` *belongs* to `.L`.

> [!Note]
> Combining an *enum-definition* with *label sets* forms nominal subsets without repeating the enum name while keeping distinct *enum-definitions* disjoint across modules: `TokenKind ∩ (.Let ∪ .Pub ∪ .Mut)` contains only those three *values* of `TokenKind`, and `TokenKind \ .Eof` excludes only `TokenKind.Eof`. For concise construction of *enum-values* within a scope, *enum-definitions* also support `let` destructuring (see [value_updates_and_destructuring.md](value_updates_and_destructuring.md)).

## Match selectors

In [Appendix B](../spec/appendix_b_grammar.bnf), replace `<match-selector> ::= <expression> | ":" <expression>` with:

```bnf
<match-selector> ::= <disjunction>
```

Value and action arms retain their `<arrow-value-body>` and `<arrow-action-body>` grammar ([brace_control_flow_and_fn_bodies.md](brace_control_flow_and_fn_bodies.md)). Because `<disjunction>` excludes unparenthesized `<arrow-lambda-literal>`, an arrow-bodied lambda used as a selector requires enclosing parentheses; at the selector boundary, a parenthesized expression `(S) => body` is a complete selector.

1. Evaluate the subject once in a value context and save the resulting *value*.
2. Visit arms in source order. Evaluate each reached selector once in a value context. It MUST yield a *set*.
3. Test the saved *value* against that *set* once. On `true`, evaluate the body and end the search. On `false`, proceed to the next arm. Divergence, **panic**, or an **error** during either evaluation propagates. Later selectors are evaluated only after earlier tests yield `false`.
4. Arms MUST cover the subject's *constraint*. Reaching the end without a match is an **error** in Dynamic Chirp.

### Migration

To preserve an existing `match`, replace each plain selector expression `v` with `{v}` and remove the colon from each `: S` selector. With [comparison sets](../spec/03_core_language.md#comparison-sets), `==v` is another spelling for `{v}` (parenthesize a compound bound as needed). Apply the rewrite to named *sets* as well: if `small = {1, 2}`, an old plain arm `small => body` becomes `{small} => body`; leaving it as `small => body` silently selects the integers `1` and `2` instead.

> [!Note]
> [Scalar match arms](../spec/03_core_language.md#conditional-evaluation-and-iteration) proposes `v -> body` for exact-value matching, including selectors such as `12 -> body`, `'a' -> body`, and `"abc" -> body`.

## Bootstrap queries

For a *label set* `.L`, `_natures_in_set(.L)` yields the conservative bound `_nature`. Both `_is_finite(.L)` and `_is_enumerable(.L)` yield `false`. Intersecting a *label set* with a finite enumeration permits filtering that enumeration by the terminating label test.

For `belongs_range(self=.L, candidates=C)`, use the following answers:

| Candidate *set* `C` | Boolean range |
| --- | --- |
| *Enumerated set* | Collect the answers for its entries. For zero entries return `{false}`. |
| *Enum-definition* | `{false}` if it lacks symbol `L`, `{true}` if its sole symbol is `L`, otherwise `{true, false}`. |
| Any other *nature* (including *struct-definitions*, `_record`, and scalar *natures*) | `{false}`. |
| Other candidate *sets* | `{true, false}`, or a tighter answer established under the *set* protocol. |

## Refinement and exhaustiveness

For every reachable selector, Static Chirp MUST establish that it yields a *set* on normal completion and that evaluating it and testing the remaining candidates cannot encounter an **error**. Track the remaining candidates for the saved subject, starting with its flow-refined *constraint*. For a known selector *set* `S` and remainder `R`, a successful test establishes `R ∩ S` for the body and a failed test leaves `R \ S` for subsequent arms. Retain only facts valid in the state where they are used. In particular, transfer a fact about the saved *value* to a *binding* or member path only while that path still holds the saved *value* (a selector can reassign the original *binding* even when the selector ultimately fails).

For a selector whose *set* is unknown, the prior remainder is a conservative bound on either branch, subject to the same validity rule. For a successful `==expr` selector, the saved subject also *belongs* to the bound's *value-range* at evaluation. Static Chirp MUST establish that control cannot reach the end with an unmatched candidate. Establishing that the final remainder is *coextensive* with the *empty set* suffices. Coverage alone does not license skipping selector evaluation or a test that could diverge or **panic**.

### Vacuous selectors

For every reachable arm where the remaining candidate *set* `R` is not established *coextensive* with the *empty set* `{}`, Static Chirp MUST reject the arm if testing the selector *set* `S` over `R` is established to yield only `false` (for example, `belongs_range(self=S, candidates=R)` yields `{false}`, making `R ∩ S` *coextensive* with `{}`). When `R` itself is already established *coextensive* with `{}` because earlier arms covered all candidates, the arm is unreachable and does not contribute to the `match`'s result *constraint* (implementations MAY emit a warning). Dynamic Chirp MAY emit a warning when a selector is statically known to reject all remaining candidates.

For candidates already narrowed to a subset `R` of an *enum-definition* `E`, a successful `.L` arm retains exactly the *values* of `R` equal to `E.L` if that symbol exists, and none otherwise. A failed test removes only that *value*, if present. Symbol lookup on an *enum-definition*, as in `colors.red`, retains its ordinary meaning.

```chirp
let Tcp = struct { host: string, port: u16 };
let Unix = struct { socket: string };
let State = enum { idle, closed };

let describe(ep: State ∪ Tcp ∪ Unix) => match (ep) {
    .idle   => "idle",
    .closed => "closed",
    Unix    => ep.socket,
    Tcp     => ep.host,
};
```

> [!Note]
> - For binary `==` and `!=` involving *label-set* *values*, see the [disjoint comparison proposal](../spec/03_core_language.md#label-sets).
> - Grouping multiple labels in a `match` arm uses set union (`.Plus ∪ .Minus => ...`). Writing `{.Plus, .Minus} => ...` constructs an *enumerated set* whose entries are the two *label-set* *values* `.Plus` and `.Minus`; for `tok.kind: TokenKind`, `belongs_range` over `TokenKind` yields `{false}`, so the vacuous-selector rule rejects both `{.Plus, .Minus} => ...` and misspelled labels such as `.EoF => ...` in Static Chirp.

---

# Stage 2: Record and Struct Label Matching (Follow-On Extension)

> [!Note]
> **Lifecycle:** After Stage 1 is adopted into the core language and interpreter, this section may spin off into a standalone proposal for dedicated review—or be dropped if *struct-definition* and `shape { L: _any }` selectors prove sufficient in practice.

## Proposed expansion (for future review)

Stage 2 would broaden `.L` so that a *value* *belongs* to `.L` when it is:

- an *enum-value* with symbol `L`,
- a *record* with field `L`, or
- a *struct-value* with member `L`.

For *records* and *struct-values*, `.L` would agree with `shape { L: _any }`, and a *record* or *struct-value* could satisfy several labels simultaneously.

Under Stage 2:

- **`belongs_range(self=.L, candidates=C)`** would update three rows (while keeping `_natures_in_set(.L)` at `_nature`):
  - *Struct-definition*: `{true}` if it declares slot `L`, otherwise `{false}`.
  - *Shape*: `{true}` if it declares field `L`, otherwise `{true, false}` (*shapes* admit additional fields).
  - `_record`: `{true, false}`.
  - Any other non-enum *nature*: `{false}`.
- **Field projection refinement:** When a successful `.L` test leaves only *records* and *struct-values* in the remainder, `v.L` becomes a valid field or member projection (with *constraint* from the remaining candidates, or `_any` for an open *shape*'s extra field). An *enum-value* in the remainder prevents inferring field access from `.L` alone.

```chirp
// Possible under Stage 2 without naming `Unix` or `Tcp`:
let describe(ep: State ∪ Tcp ∪ Unix) => match (ep) {
    .idle   => "idle",
    .closed => "closed",
    .socket => ep.socket,
    .host   => ep.host,
};
```

## Open questions to resolve if Stage 2 spins off

1. **Forward-compatibility shift on *records* and *struct-values*:** Adopting Stage 2 changes `v ∈ .L` from `false` to `true` (and `v ∈ ~.L` from `true` to `false`) for *records* and *struct-values* possessing `L`, and widens `belongs_range` over *struct-definitions*, *shapes*, and `_record`.
2. **Need vs. collision hazard:** *Struct-definitions* (`Unix => ep.socket`) and *shapes* (`shape { socket: _any } => ep.socket`) already cover nominal and structural matching. Does the brevity of `.socket => ep.socket` outweigh the risk of an *enum-value* symbol and a *struct-definition* slot colliding under the same `.name` in a union?

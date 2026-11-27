STATUS: Needs revision

# Proposal: Structural label sets and set-based matching

> [!Note]
> This draft extends the core language, bootstrap set queries, and static analysis. Every match selector denotes a set. A label such as `.red` supplies a reusable set expression. [Comparison sets](../03_core_language.md#comparison-sets) supply additional selectors, such as `==colors.red` and `<0`. Exact-value matching also works with the existing `{v}` syntax.

## Label sets

Add `"." IDENT` as a primary expression in [Appendix B](../appendix_b_grammar.bnf). Existing lexical rules distinguish `.` from `..` and `..=` by longest match. In `colors.red`, the dot following the receiver retains its postfix meaning. In `.red`, the identifier supplies the label directly, without a binding lookup.

A label set has a distinct built-in nature implementing the set trait. A value belongs to `.L` exactly when it is an enum-value with symbol `L`, a record with field `L`, or a struct-value with member `L`. The test examines immutable structure and always completes with a Boolean. Its answer and the answer for `~.L` are stable across permitted registry extensions. Two label sets are the same exactly when their identifiers are the same under the lexical identifier rules.

For records and struct-values, `.L` agrees with `shape { L: _any }`. An enum-value with symbol `L` also belongs to `.L`. For an enum-definition `E` declaring `L`, exactly one value of `E` belongs to `.L`. A record or struct-value can satisfy several labels simultaneously.

> [!Note]
> Combining an *enum-definition* with label sets forms nominal subsets without repeating the enum name while keeping distinct *enum-definitions* disjoint across modules: `TokenKind ∩ (.Let ∪ .Pub ∪ .Mut)` contains only those three values of `TokenKind`, and `TokenKind \ .Eof` excludes only `TokenKind.Eof`. For concise construction of enum values within a scope, *enum-definitions* also support `let` destructuring (see [value_updates_and_destructuring.md](value_updates_and_destructuring.md)).

## Match selectors

Replace the two selector alternatives with a single expression followed by the arm delimiter `=>`. At the selector boundary, a parenthesized expression followed by the delimiter is a complete selector, as in `(S) => body`. A lambda literal used as the entire selector requires enclosing parentheses. Value and action arm bodies retain their existing grammar.

1. Evaluate the subject once in a value context and save the resulting value.
2. Visit arms in source order. Evaluate each reached selector once in a value context. It MUST yield a set.
3. Test the saved value against that set once. On true, evaluate the body and end the search. On false, proceed to the next arm. Divergence, **panic**, or an **error** during either evaluation propagates. Later selectors are evaluated only after earlier tests yield false.
4. Arms MUST cover the subject's constraint. Reaching the end without a match is an **error** in Dynamic Chirp.

### Migration

To preserve an existing match, replace each plain selector expression `v` with `{v}` and remove the colon from each `: S` selector. With comparison sets, `==v` is another spelling for `{v}` (parenthesize a compound bound as needed). Apply the rewrite to named sets as well. If `small = {1, 2}`, an old plain arm `small => body` becomes `{small} => body`. Leaving it as `small => body` silently selects the integers 1 and 2 instead.

## Bootstrap queries

For a label set `.L`, `_natures_in_set(.L)` yields the conservative bound `_nature`. Both `_is_finite(.L)` and `_is_enumerable(.L)` yield false. Intersecting a label with a finite enumeration permits filtering that enumeration by the terminating label test.

For `belongs_range(self=.L, candidates=C)`, use the following answers.

| Candidate set `C` | Boolean range |
| --- | --- |
| Enumerated set | Collect the answers for its entries. For zero entries return `{false}`. |
| Enum-definition | `{false}` if it lacks the symbol, `{true}` if its sole symbol is `L`, otherwise `{true, false}`. |
| Struct-definition | `{true}` if it declares the slot, otherwise `{false}`. |
| Shape | `{true}` if it declares the field, otherwise `{true, false}`. Shapes admit additional fields. |
| Nature other than a struct-definition, enum-definition, or `_record` | `{false}`. |
| Other candidate sets, including `_record` | `{true, false}`, or a tighter answer established under the set protocol. |

## Refinement and exhaustiveness

For every reachable selector, Static Chirp MUST establish that it yields a set on normal completion and that evaluating it and testing the remaining candidates cannot encounter an **error**. Track the remaining candidates for the saved subject, starting with its flow-refined constraint. For a known selector set `S` and remainder `R`, a successful test establishes `R ∩ S` for the body and a failed test leaves `R \ S` for subsequent arms. Retain only facts valid in the state where they are used. In particular, transfer a fact about the saved value to a binding or member path only while that path still holds the saved value. A selector can reassign the original binding even when the selector ultimately fails.

For a selector whose set is unknown, the prior remainder is a conservative bound on either branch, subject to the same validity rule. For a successful `==expr` selector, the saved subject also belongs to the bound's value-range at evaluation. Static Chirp MUST establish that control cannot reach the end with an unmatched candidate. Establishing that the final remainder is coextensive with the empty set suffices. Coverage alone does not license skipping selector evaluation or a test that could diverge or **panic**.

### Vacuous selectors and disjoint sameness comparisons

- **Vacuous `match` selectors:** For every reachable arm where the remaining candidate *set* `R` is not established *coextensive* with the *empty set* `{}`, Static Chirp MUST reject the arm if testing the selector *set* `S` over `R` is established to yield only `false` (for example, `belongs_range(self=S, candidates=R)` yields `{false}`, making `R ∩ S` *coextensive* with `{}`). When `R` itself is already established *coextensive* with `{}` because earlier arms covered all candidates, the arm is unreachable and does not contribute to the `match`'s result *constraint* (implementations MAY emit a warning). Dynamic Chirp MAY emit a warning when a selector is statically known to reject all remaining candidates.
- **Disjoint sameness comparisons (`==` and `!=`):** For a reachable binary *sameness* comparison `lhs == rhs` or `lhs != rhs` where neither operand's flow-refined *constraint* (`C_lhs` or `C_rhs`) is established *coextensive* with `{}`, Static Chirp MUST reject the comparison if `_natures_in_set(C_lhs)` and `_natures_in_set(C_rhs)` are established disjoint (their intersection is *coextensive* with `{}`). Dynamic Chirp evaluates `==` and `!=` under ordinary *sameness* (yielding `false` and `true` respectively across distinct *natures*) and MAY emit a warning.

For candidates already narrowed to a subset `R` of an enum-definition `E`, a successful `.L` arm retains exactly the values of `R` equal to `E.L` if that symbol exists, and none otherwise. A failed test removes only that value, if present. For candidates of a single struct-definition, the declared slots determine the answer for every candidate.

When a successful label test leaves only records and struct-values, `v.L` is a valid field or member projection. Its constraint comes from the remaining candidates. An open shape that permits an extra field `L` only guarantees `_any` for that extra field. An enum-value in the remainder prevents inferring field access from the label alone. Symbol lookup on an enum-definition, as in `colors.red`, has its ordinary meaning.

```chirp
let Tcp = struct { host: string, port: u16 };
let Unix = struct { socket: string };
let State = enum { idle, closed };

let describe = (ep: State ∪ Tcp ∪ Unix) => match (ep) {
    .idle   => "idle",
    .closed => "closed",
    .socket => ep.socket,
    .host   => ep.host,
};
```

> [!Note]
> - `tok.kind ∈ .Eof` tests *belonging*. Binary `tok.kind == .Eof` compares an *enum-value* of `TokenKind` with the *label-set* *value* `.Eof` (yielding `false` in Dynamic Chirp); because their possible *natures* are disjoint, Static Chirp rejects `tok.kind == .Eof` (along with cross-enum mistakes such as `colors.red == signals.red`), while still allowing same-*nature* constant comparisons such as `debug == true`.
> - Grouping multiple labels in a `match` arm uses set union (`.Plus ∪ .Minus => ...`). Writing `{.Plus, .Minus} => ...` constructs an *enumerated set* whose entries are the two *label-set* *values* `.Plus` and `.Minus`; for `tok.kind: TokenKind`, `belongs_range` over `TokenKind` yields `{false}`, so the vacuous-selector rule rejects both `{.Plus, .Minus} => ...` and misspelled labels such as `.EoF => ...` in Static Chirp.

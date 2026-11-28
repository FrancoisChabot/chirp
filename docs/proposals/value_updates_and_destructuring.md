STATUS: Needs revision

# Proposal: Value-Oriented State Updates and Record/Struct Destructuring

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 2–3, Chapter 5, and Appendices A–B once adopted.
>
> **Summary of approach:**
> - **Pure value-semantics path assignment (`state.line = n`, Layer 2 & 3):** Extends assignment targets from bare identifiers to member paths rooted at a *mutable* *binding*, desugaring to bottom-up immutable *record*/*struct-value* reconstruction and rebinding—matching the existing note in [02_exec_model.md](../spec/02_exec_model.md#bindings-and-constraints).
> - **Compound assignment (`cur += 1`, `state.line += 1`, Layer 3):** Sugar for reading, applying a binary operator, and reassigning a mutable target while evaluating the path once.
> - **Functional record/struct update (`{ ..base, field = val }`, Layer 3):** Produces a new *record* from an existing *record* or *struct-value* with selected fields overridden, usable directly inside *struct* constructors (`Cursor({ ..cur, pos = clamped })`).
> - **Record, struct, and enum destructuring in `let` (`let { item, next } = step;`, Layer 3):** Binds named fields, members, or enum symbols from a *record*, *struct-value*, or *enum-definition* without introducing reference mutability or new keywords.

---

## 1. Data model impact ([01_data_model.md](../spec/01_data_model.md))

This proposal makes **no changes** to the data model. All *values* remain immutable, *bindings* remain non-*values*, and no aliasing or reference lifetimes are introduced.

---

## 2. Execution model additions ([02_exec_model.md](../spec/02_exec_model.md))

### Path assignment on mutable bindings

Let `x.f1.f2...fk = rhs` be a path assignment with `k ≥ 1` member projections rooted at binding `x`:

1. `x` MUST be an in-scope *mutable* *binding*.
2. Let `v_0` be the *value* currently held by `x`. For each step `i` from `1` to `k`:
   - `v_{i-1}` MUST be a *record* or a *struct-value* having a field or member named `f_i`.
   - Let `v_i` be `v_{i-1}.f_i` (not needed for `i = k` except to verify that `f_k` exists on `v_{k-1}`).
3. Evaluate `rhs` in a value context, yielding `new_k`.
4. Reconstruct bottom-up from `i = k` down to `1`, forming `new_{i-1}` from `v_{i-1}` with field/member `f_i` replaced by `new_i`:
   - If `v_{i-1}` is a *record*, `new_{i-1}` is the *record* with the exact same keys as `v_{i-1}`, retaining all other field *values* and mapping `f_i` to `new_i`.
   - If `v_{i-1}` is a *struct-value* of *struct-definition* `S`, construct `new_{i-1}` via `S`'s [construction rules](../spec/01_data_model.md#construction) on the exact-field *record* of `v_{i-1}`'s members with `f_i` replaced by `new_i` (checking `f_i`'s slot *constraint*, `S`'s *whole-record predicate* if present, and [registry stability](../spec/02_exec_model.md#registry-stability-of-constraints) when the *trait registry* is open).
5. Reassign `x` to `new_0`, checking that `new_0` *belongs* to `x`'s *constraint* (and establishing registry stability when open).
6. **Atomicity on failure:** If any evaluation, slot check, *invariant* check, or binding constraint check fails with an **error**, **panic**, or divergence, `x` MUST NOT be observed with a partially updated value.

> [!Note]
> - Path assignment never mutates any other binding or closure capture that previously observed `v_0` (or any intermediate `v_i`).
> - In Compiled Runtime, when the compiler establishes that `v_0` (and intermediate values along the path) are uniquely owned by `x`, the update may be performed in-place in memory while preserving exact value semantics.
> - Multi-field invariant preservation: if a *struct-definition* `Span` has invariant `start <= end` and a mutation needs to change both `start` and `end` simultaneously across an intermediate state that would violate `start <= end`, use functional struct update `span = Span({ ..span, start = new_start, end = new_end });` instead of two sequential path assignments.

### Compound assignment

For a compound assignment `<lvalue> <op>= <rhs>` (where `<op>` is one of `+`, `-`, `*`, `/`, `%`):

1. Read the current *value* `cur_val` at `<lvalue>` (verifying mutability of the root binding and existence of every intermediate field/member along the path).
2. Evaluate `<rhs>` in a value context, yielding `delta`.
3. Evaluate `cur_val <op> delta` according to the semantics of `<op>`, yielding `updated`.
4. Perform the path assignment `<lvalue> = updated` using the already-resolved root and intermediate values (without re-evaluating `<rhs>`).

---

## 3. Core language & grammar additions ([03_core_language.md](../spec/03_core_language.md), [appendix_a_lexical.md](../spec/appendix_a_lexical.md), [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf))

### Lexical additions ([appendix_a_lexical.md](../spec/appendix_a_lexical.md))

Add compound assignment tokens to the operator table:

| Role | Tokens |
| --- | --- |
| Compound assignment | `+=` `-=` `*=` `/=` `%=` |

### Path and compound assignment grammar

Update `<action>` in [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf#L6):

```bnf
<lvalue> ::= IDENT | <lvalue> "." IDENT
<compound-op> ::= "+=" | "-=" | "*=" | "/=" | "%="

<action> ::= <declaration>
           | <lvalue> "=" <expression>
           | <lvalue> <compound-op> <expression>
           | "break" | "continue"
           | ...
```

### Functional record update (`{ ..base, ... }`)

Extend `<braced-literal>` in [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf#L74):

```bnf
<braced-literal> ::= "{" "}"
                   | "{" <expressions> <trailing-comma> "}"
                   | "{" IDENT <constraint> <predicate-clause> "}"
                   | "{" <fields> <trailing-comma> "}"
                   | "{" ".." <expression> <update-tail> "}"

<update-tail> ::= <trailing-comma> | "," <fields> <trailing-comma>
```

Semantics of `{ ..base, k1 = e1, ..., kn = en }`:

1. Evaluate `base` in a value context. The yielded *value* `b` MUST be a *record* or a *struct-value*.
2. Evaluate `e1`, ..., `en` in source order in value contexts, yielding `v1`, ..., `vn`.
3. The field keys `k1`, ..., `kn` MUST be pairwise distinct.
4. Yield a *record* containing every field/member of `b` together with each `ki = vi`; for any key `ki` already present in `b`, `vi` replaces `b`'s value for `ki`.

> [!Note]
> - `{ ..base, ... }` always yields a *record* (never silently constructs a *struct-value*). To update a *struct-value* of `Cursor`, pass the updated record explicitly to `Cursor`: `Cursor({ ..cur, pos = clamped })`. This ensures `Cursor`'s slot constraints, unknown-key rejection, and whole-record invariant are always explicitly validated.
> - `{ ..cur }` with no field overrides projects a *struct-value* to its exact-field *record*.
> - Leading `..` inside `{ ... }` is unambiguous with infix range `a..b` because no `<expression>` can begin with `..`.

### Record, struct, and enum destructuring in `let`

Extend `<declaration>` in [appendix_b_grammar.bnf](../spec/appendix_b_grammar.bnf#L28):

```bnf
<declaration> ::= "let" <modifiers> IDENT <constraint> "=" <expression>
                | "let" <destructure-modifiers> "{" <destructure-items> <trailing-comma> "}" "=" <expression>

<destructure-modifiers> ::= ε | "pub" | "final" | "pub" "final"
<destructure-items> ::= <destructure-item> | <destructure-item> "," <destructure-items>
<destructure-item> ::= <item-mut> IDENT <constraint>
                     | IDENT "=" <item-mut> IDENT <constraint>
<item-mut> ::= ε | "mut"
```

Semantics of `let <destructure-modifiers> { item_1, ..., item_n } = expr;`:

1. Each destructure item extracts a named source field, member, or enum symbol `src_i`, binds a local identifier `local_i` (equal to `src_i` in shorthand form `<item-mut> src_i [: C_i]`, or the right-hand identifier in renamed form `src_i = <item-mut> local_i [: C_i]`), with optional `mut` and optional constraint `C_i`.
2. All `local_i` identifiers MUST be pairwise distinct within the destructuring declaration. (Extracting the same `src_i` into two different local identifiers is permitted.)
3. Evaluate each present constraint expression `C_i` once, in source order, in the surrounding scope; each MUST yield a *set*.
4. Evaluate `expr` in a value context, yielding `v`.
5. `v` MUST be either:
   - a *record* or *struct-value* possessing every `src_i` (satisfying `shape { src_1: _any, ..., src_n: _any }`), or
   - an *enum-definition* declaring every symbol `src_i`.
   Unmentioned fields, members, or symbols of `v` are ignored.
6. For each item `i` in source order, initialize the binding `local_i` with `v.src_i` under the ordinary `let` binding rules (including constraint check against `C_i` if given, or inferred from the flow-refined constraint of `v.src_i` if omitted, plus registry stability when open).
7. Any `pub` or `final` modifier in `<destructure-modifiers>` applies to every introduced binding `local_i`. Per-item `mut` makes that specific binding mutable (`pub` or `final` combined with `mut` follows the same modifier rules as single-binding `let`).

> [!Note]
> - Using `field = local` for renaming preserves `:` strictly for *constraints* everywhere in Chirp (`let { item: Token, next = mut cur: Cursor } = step;`) and introduces zero new keywords.
> - Allowing *enum-definitions* as destructuring sources lets modules and functions bring selected *enum-values* into lexical scope explicitly (`let { InvalidEscape, BareUnderscore } = LexErrorKind;`) without introducing wildcard scope imports or context-dependent name resolution.

---

## 4. Static analysis additions ([05_static_analysis.md](../spec/05_static_analysis.md))

- **Path assignment:** Static Chirp MUST establish that `x` is mutable, every prefix along `x.f1...fk` is guaranteed to be a *record* or *struct-value* containing the next field/member, every reconstructed *struct-definition* along the path cannot fail construction (slot constraints and invariants), and the reconstructed root value's constraint is a *subset* of `x`'s declared constraint. Flow-sensitive refinements on `x` are updated to reflect the new field/member value while preserving unaffected member refinements.
- **Functional record update:** If `base`'s constraint is a *struct-definition* `S` or *shape* `H`, the resulting record's constraint carries every unmodified field constraint from `S`/`H` together with the new expressions' constraints for overridden keys. Any whole-record invariant of `S` is NOT assumed to carry over automatically until validated by re-constructing `S` (or re-establishing the invariant).
- **Destructuring:** Static Chirp MUST establish that every candidate in `expr`'s constraint is either a *record* or *struct-value* possessing `src_1, ..., src_n` or an *enum-definition* declaring symbols `src_1, ..., src_n` (for example, `expr`'s constraint is a *subset* of `shape { src_1: _any, ..., src_n: _any }`, or `{E}` for an *enum-definition* `E` declaring every `src_i`), and that each projected `v.src_i`'s constraint is a *subset* of its corresponding `C_i` (when specified).

---

## 5. Worked examples

> [!Note]
> All examples below are informational.

```chirp
// Functional struct update eliminates manual field copying:
let advance(cur: Cursor, count: u64 = 1) => do {
    let next = cur.pos + count;
    let clamped = if (next <= str.len(cur.src)) next else str.len(cur.src);
    Cursor({ ..cur, pos = clamped })
};

// Path assignment + compound assignment on a mutable scanner state:
let ScannerState = struct {
    cur:  str.Iter,
    line: u64 = 1,
};

let skip_ws(initial: ScannerState) => do {
    let mut state: ScannerState = initial;
    while (state.cur ∈ @whitespace) do {
        if (*state.cur == '\n') do {
            state.line += 1;
        }
        state.cur += 1;
    }
    state
};

// Destructuring multi-value immutable returns cleanly:
let pub lex(src: string) => do {
    let mut cur: str.Iter = str.Iter({ src = src });
    let mut tokens: vec.Vec(Token) = vec.empty(Token);
    let mut errors: vec.Vec(LexError) = vec.empty(LexError);

    while (true) do {
        let { item, next } = scan_next(cur);
        cur = next;

        match (item) {
            Token => do {
                tokens = vec.push(list=tokens, item=item);
                if (item.kind == TokenKind.Eof) break;
            },
            LexError => do {
                errors = vec.push(list=errors, item=item);
            },
        }
    }

    LexResult({ tokens = tokens, errors = errors })
};
```

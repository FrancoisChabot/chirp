STATUS: Draft

# Proposal: Trait Definition, Implementation Syntax, and Implementation Lookup

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–5, Appendices A–B, and `00_fundamental.chirp` once adopted.
>
> **Summary of approach:**
> - **Trait definition shorthand (`trait(Self) { ... }`, Layer 3):** Introduces a primary expression that desugars directly to `_make_trait(fn(Self: _nature) => struct { ... })`, matching the `struct` / `enum` / `shape` / `rec` surface family without requiring bootstrap bindings to be in scope.
> - **Trait implementation statement (`impl T for N { ... }`, Layer 3):** Introduces a brace-ended statement that evaluates `T` and `N` once, resolves `_interface_of(T)(N)`, constructs the interface *struct-value* from the supplied fields (with optional `name(params) body` shorthand for callable slots), and registers it via `_implement`.
> - **Implementation lookup via `_Indexable` (`T[N]`, Layer 1, 2, 4 & 5):** Gives the built-in *trait nature* (`_trait`) a fixed, non-overridable implementation of `_Indexable` ([dereference_and_iterators.md](dereference_and_iterators.md)), so `T[N]` retrieves `N`'s registered implementation of `T` with zero new lookup syntax or keywords.
> - **Open design area (value-dispatched invocation):** `T[N]` cleanly handles nature-indexed lookup (`let { le } = _Orderable[T];`), while ergonomic invocation when only a *value* (not its *nature*) is in hand (`_Orderable[_nature_of(a)].le(...)`) remains open for further iteration (see [Open questions](#6-open-questions)).

---

## 1. Data model impact ([01_data_model.md](../01_data_model.md))

This proposal introduces **no new natures or traits** to the data model.

### Built-in `_Indexable` implementation for `_trait`

Assuming `_Indexable` from [dereference_and_iterators.md](dereference_and_iterators.md), the built-in *trait nature* (`_trait`) carries a fixed, non-overridable built-in *implementation* of `_Indexable` (alongside its built-in *implementation* of `_Set`):

- `can_index`:
  - Takes `{self = T, index = N}` where `T` is a *trait* and `N` is any *value*.
  - Yields `true` exactly when `N` has intrinsic *nature* `_nature` and the current *trait registry* contains an *implementation* *struct-value* for `(T, N)`.
  - Always terminates and respects *sameness* in both `self` and `index`.
- `index`:
  - Takes `{self = T, index = N}` where `can_index` yields `true`.
  - Yields the *implementation* *struct-value* stored for `(T, N)`.
  - Always terminates and respects *sameness* in both `self` and `index`.

> [!Note]
> - Requiring `index` to be a *nature* avoids any ambiguity when inspecting a *nature* itself (since *natures* are *values* of `_nature` and may both be targets of *implementations* and carry *implementations* on `_nature`).
> - The intrinsic *sameness trait* illustrates the distinction. Every *nature* implements it intrinsically, so testing whether a value belongs to that trait yields `true`. For a pair with only that intrinsic implementation, `can_index` yields `false`.

---

## 2. Execution model additions ([02_exec_model.md](../02_exec_model.md))

### Evaluating `trait(Self) { ... }`

Evaluating a *trait definition* `trait(Self) { slots [| pred] }`:

1. Captures outer *bindings* referenced within the slot *constraints*, slot defaults, or optional `| pred` by value (as in *computation* capture).
2. Forms the *interface factory* *computation* `fn(Self: _nature) => struct { slots [| pred] }` with a stable *origin* at the `trait` definition site (and with the inner `struct` carrying a stable *origin* at that same definition site). The parameter *constraint* is the intrinsic *nature-of-natures* directly, without name lookup.
3. Constructs and yields the *trait* with that *interface factory* and a stable *origin* at the `trait` definition site.

Because *traits* use [sameness by origin and components](../01_data_model.md#sameness-by-origin-and-components), evaluating the same `trait(Self) { ... }` definition site with the *same* captured *values* yields the *same* *trait*, while distinct `trait(Self) { ... }` sites yield distinct *traits* even if their bodies are textually identical.

### Evaluating `impl T for N { entries... }`

Evaluating an *implementation statement* `impl T_expr for N_expr { entries... }` completes without yielding a *value* and proceeds in the following deterministic order:

1. Evaluate `T_expr` in a value context, yielding `T`. `T` MUST have intrinsic *nature* `_trait`.
2. Evaluate `N_expr` in a value context, yielding `N`. `N` MUST have intrinsic *nature* `_nature`.
3. Resolve the *interface* *struct-definition* `I` for `(T, N)` under [Interface resolution](../02_exec_model.md#interface-resolution).
4. Evaluate each entry in `{ entries... }` in source order in the surrounding scope:
   - An entry `k = expr` evaluates `expr` in a value context.
   - A shorthand entry `k(params) [: R] body` forms the corresponding *computation* `fn(params) [: R] body` at that entry's definition site (capturing outer *bindings* by value).
   - Field identifiers `k` MUST be pairwise distinct.
   - Form the *record* `fields` mapping each `k` to its evaluated *value*.
5. Construct the *implementation* *struct-value* `v` of `I` from `fields` under [Construction](../01_data_model.md#construction) (applying `I`'s slot defaults, checking slot *constraints* and any *whole-record predicate*, and establishing [registry stability](../02_exec_model.md#registry-stability-of-constraints) when the *trait registry* is open).
6. Register `v` as the *implementation* of `T` on `N` under [Registration](../02_exec_model.md#registration) and [Sealing and freezing](../02_exec_model.md#sealing-and-freezing). Re-registering the *same* *implementation* is a no-op even when `T` is sealed. Adding an *implementation* to a sealed *trait* or replacing an existing *implementation* is an **error**.

Divergence, **panic**, or an **error** at any step propagates immediately. The enclosing `impl` registers its *implementation* only in step 6, after successful construction. Effects already performed while evaluating operands or entries persist, including registrations and sealings.

> [!Note]
> - `impl` introduces no implicit `Self` binding; the target *nature* is already named (or bound in the enclosing scope when registering inside a generic helper).
> - Because `T_expr` and `N_expr` are ordinary expressions, `impl` works uniformly for top-level registrations (`impl _Add for Cursor { ... }`), module-qualified traits (`impl math.Ring for Matrix(int) { ... }`), and staging helpers (`let register_ops(N: _nature) { impl _Orderable for N { ... } }`).

### Registry stability of `T[N]`

Once the operands of `T[N]` have been evaluated, the registry lookup is *pure*.

- Because registration is monotonic and non-replacing, once `can_index(self=T, index=N)` yields `true` in a registry state `R`, it yields `true` and `T[N]` yields the *same* *struct-value* in every *permitted extension* of `R`. Evaluating `T[N]` therefore does NOT require sealing `T`.
- A `false` answer for a key whose *nature* differs from `_nature` remains `false` in every *permitted extension*. When a `false` answer depends on an absent registration that could still be added, persistent commitments follow [Registry stability of constraints](../02_exec_model.md#registry-stability-of-constraints).

---

## 3. Core language & grammar additions ([03_core_language.md](../03_core_language.md), [appendix_a_lexical.md](../appendix_a_lexical.md), [appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

### Lexical additions ([appendix_a_lexical.md](../appendix_a_lexical.md))

Add `trait` and `impl` to the word tokens table:

| Role | Spellings |
| --- | --- |
| Nature, shape, trait, lambda, and signature forms | `struct`, `enum`, `shape`, `trait`, `fn`, `sig` |
| Trait implementation | `impl` |

`for` is already a reserved word. The parser accepts the `trait` and `impl` word tokens as named argument labels so calls such as `_implement(trait=T, on=N, impl=v)` retain their existing meaning. Each label names the parameter with the same spelling.

### Grammar additions ([appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

Add `<trait-definition>` to `<primary>` and `<impl-statement>` to `<action>` and `<brace-ended-statement>`. In `<arguments>`, use `<named-arguments>` in place of `<fields>` so the keyword labels are accepted in calls. Record fields continue to use `<fields>`.

```bnf
<action> ::= <declaration> | IDENT "=" <expression> | "break" | "continue"
           | <statement-block> | <loop-statement> | <action-if> | <statement-match>
           | <impl-statement>

<brace-ended-statement> ::= <statement-block> | <statement-match>
                          | <loop-statement> | <brace-ended-if>
                          | <brace-ended-named-function> | <impl-statement>

<primary> ::= IDENT | INTEGER | CHAR | STRING | "(" <expression> ")"
            | <braced-literal> | <struct-definition> | <enum-definition>
            | <shape-expression> | <trait-definition> | <value-block>
            | <value-if> | <value-match>
            | <control-lambda-literal> | <signature-expression>

<trait-definition> ::= "trait" "(" IDENT ")" "{" "}"
                     | "trait" "(" IDENT ")" "{" <slots> <record-tail> "}"

<impl-statement> ::= "impl" <disjunction> "for" <disjunction> "{" <impl-entries> "}"
<impl-entries>   ::= ε | <impl-entry-list> <trailing-comma>
<impl-entry-list> ::= <impl-entry> | <impl-entry> "," <impl-entry-list>
<impl-entry>     ::= IDENT "=" <expression>
                   | IDENT <parameter-list> <fn-body>

<arguments>       ::= ε | <expression> <trailing-comma> | <named-arguments> <trailing-comma>
<named-arguments> ::= <named-argument> | <named-argument> "," <named-arguments>
<named-argument>  ::= <argument-label> "=" <expression>
<argument-label>  ::= IDENT | "trait" | "impl"
```

> [!Note]
> - Using `<disjunction>` for both the trait and target expressions in `<impl-statement>` excludes unparenthesized `<arrow-lambda-literal>`s (and `<jump-expr>`s when [early_exits_and_constrained_blocks.md](early_exits_and_constrained_blocks.md) is adopted), so `impl T for N { ... }` parses unambiguously before `for` and `{`.
> - Because `<impl-statement>` is a `<brace-ended-statement>`, it MAY omit a trailing `;` in statement lists.
> - Inside `<impl-entries>`, an empty body `impl Marker for Foo {}` constructs `I({})` (valid when `I` has no required slots).

### Interactions with other proposals

- **[Inline result constraints](../03_core_language.md#lambdas-calls-and-signatures):** Inserts `<opt-result-constraint>` into the callable-slot shorthand of `<impl-entry>`: `IDENT <parameter-list> <opt-result-constraint> <fn-body>`.
- **[Dereference sets, indexing, and read-only iterators](dereference_and_iterators.md):** Supplies the `_Indexable` trait and `base[idx]` semantics used by `T[N]`.
- **[Leading unnamed arguments and the pipe operator](receiver_and_pipe_calls.md):** The call rules use `<named-arguments>` for both named-only calls and named arguments after a leading unnamed argument.
- **[Value updates and destructuring](value_updates_and_destructuring.md):** Pairs directly with `T[N]` to unpack operations from an implementation without repeated indexing (e.g., `let { le } = _Orderable[T];`).
- **[Recursion via `rec { ... }`](recursion.md):** A `trait(Self) { ... }` expression is neither a `struct { ... }` nor a `fn(...)` literal; if placed inside `rec { ... }`, it is classified as a `_Set` entry (since every *trait* *implements* `_Set`).

---

## 4. Static analysis additions ([05_static_analysis.md](../05_static_analysis.md))

- **Indexing safety for `T[N]`:** Under the frozen registry, Static Chirp MUST establish that `T` yields a *trait*, `N` yields a *nature*, and `can_index(self=Tr, index=Nat)` yields `true` for every reachable pair `(Tr, Nat)` of operand *values*. The proof MAY use facts that correlate the operands, such as a shared branch condition.
  - For a known *trait* `Tr`, `x ∈ Tr` establishes that `_nature_of(x)` implements `Tr`. That fact establishes `can_index(self=Tr, index=_nature_of(x))` whenever the frozen registry stores an *implementation* *struct-value* for every candidate nature that implements `Tr`.
- **Result *constraint* of `T[N]`:**
  - When `T` is established to be a specific *trait* `Tr` and `N` is established to be a specific *nature* `Nat`, `T[N]` has *value-range* `{impl}` (the singleton containing the frozen registry's *implementation*, bounded by `_interface_of(Tr)(Nat)`).
  - When `T` is established to be `Tr` and `N` ranges over a known finite set of *natures* `Ns`, `T[N]`'s *value-range* is bounded by the union of `{impl_i}` (or `_interface_of(Tr)(N_i)`) across `N_i ∈ Ns`.
  - When `N` is an abstract *nature* parameter and `can_index(self=Tr, index=N)` is established, Static Chirp MAY use `Tr`'s *interface factory* parameterized by `N` to establish slot availability and *signatures* (for example, `Tr[N].le ∈ sig(left: N, right: N -> bool)` for `Tr` equal to `_Orderable`).

---

## 5. Worked examples

> [!Note]
> All examples below are informational.

```chirp
// 1. Defining traits with `trait(Self) { ... }`:
let pub _Orderable = trait(Self) {
    le: predicates ∩ sig(left: Self, right: Self -> {true, false}),
};

let pub _Add = trait(Self) {
    rhs_domain: _Set,
    add:        _pure_fn ∩ _Callable,
    | add ∈ sig(self: Self, rhs: rhs_domain -> _any)
};

// 2. Implementing traits with `impl T for N { ... }` (using callable-slot shorthand):
impl _Orderable for Cursor {
    le(left: Cursor, right: Cursor): bool {
        if (left.src != right.src) { str.le(left=left.src, right=right.src) }
        else { left.pos <= right.pos }
    },
}

impl _Add for Cursor {
    rhs_domain = u64,
    add(self: Cursor, rhs: u64): Cursor {
        let next = self.pos + rhs;
        let clamped = if (next <= str.len(self.src)) { next } else { str.len(self.src) };
        Cursor({ ..self, pos = clamped })
    },
}

// 3. Staging helper registering an implementation for a parameterized nature:
let register_vec_eq(T: _nature) {
    let V = Vec(T);
    impl _Display for V {
        fmt(self: V): string { ... },
    }
}

// 4. Looking up implementations with `T[N]` and destructuring:
let min(T: _nature, a, b | a ∈ T && b ∈ T && a ∈ _Orderable) {
    let { le } = _Orderable[T];
    if (le(left=a, right=b)) { a } else { b }
}

// 5. Lookup from a value whose nature is not passed separately:
let is_sorted_pair(a: _Orderable, b: _Orderable | _nature_of(a) == _nature_of(b)): bool {
    let { le } = _Orderable[_nature_of(a)];
    le(left=a, right=b)
}
```

---

## 6. Open questions

> [!Note]
> This section tracks design questions to resolve before advancing this proposal past `Draft`.

1. **Value-dispatched trait invocation:**
   `T[N]` is concise when a *nature* `T` is already in scope (`_Orderable[T].le(...)`), and pairs nicely with destructuring (`let { le } = _Orderable[T];`). However, when a caller only holds a *value* `x` constrained to a *trait* (such as `x: _Display`), writing `_Display[_nature_of(x)].fmt(x)` is still verbose—repeating `x` twice and naming `_nature_of`. Candidates to explore:
   - **Trait-qualified projection / dispatch** (e.g., a dedicated operator or `|>` integration that dispatches on `_nature_of(lhs)` without polluting `.` member lookup or requiring implicit traits-in-scope).
   - **Binding `T` via `let` or a helper** vs. a first-class syntax for "extract implementation for a value's nature".
   - Ensuring any value-dispatched syntax does not break the strict separation between a *nature* value `N` (whose own *nature* is `_nature`) and a *value* of *nature* `N`.
2. **Callable-slot shorthand scope:**
   Should `name(params) [: R] body` shorthand be scoped strictly to `impl` blocks, or also allowed in ordinary record literals (`{ add(a: int, b: int) => a + b }`) for consistency?
3. **Comma termination after brace-ended callable entries in `impl`:**
   In `impl` blocks, requiring a trailing `,` after a braced callable entry (`add(...) { ... },`) matches record literals and `struct` definitions, but may feel slightly unexpected next to top-level `let f(...) { ... }` declarations that omit `;`. Worth checking whether optional commas after braced `<impl-entry>` items are cleaner or create grammar friction.

STATUS: Draft (depends on constructive definition factories)

# Proposal: Recursion via Recursive Groups (`rec { ... }`)

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–5 and Appendices A–B once adopted.
>
> **Summary of approach:**
> - **Single primitive (`rec { ... }`, Layer 3):** A `rec { ... }` expression defines a finite, non-empty *recursive group* of mutually referential *struct-definitions*, *computations*, and *recursive sets*, and evaluates to a *record* mapping each declared field identifier to its resolved *value*.
> - **No `_self` or bootstrap factories:** Because every knot's identity is fixed by the `rec` expression's syntactic *origin* and *captured values* before entry descriptors are evaluated, both direct self-recursion (including passing a recursive *nature* to pure helpers such as `Vec(Node)`) and mutual recursion across structs, sets, and functions use the exact same mechanism—with no *bound self-reference* leaves and no `_fix` / `_make_struct` / `_make_set` / `_fix_group` bootstrap boilerplate.
> - **Clean future sugar:** Single-item `let rec` declarations (for functions, structs, and sets) can later desugar directly to `rec { name ... }.name`, and [record destructuring](value_updates_and_destructuring.md) (`let { Add, Neg, Expr, eval } = rec { ... };`) lifts mutual groups directly into local scope.

---

## Adoption dependencies

[Constructive definition factories and origin tokens](constructive_definition_factories.md) is a prerequisite for this proposal:

- It establishes the unified `_origin` model across *struct-definitions*, *enum-definitions*, and *traits* before *recursive group* knot *origins* and capture-based *sameness* are added.
- It settles the boundary between standalone `struct { ... }` desugaring to `_make_struct` and direct syntactic `struct { ... }` entries inside `rec { ... }`.
- It enables testing *pure*, explicit-`origin` factory helpers (such as `_make_struct(..., origin=...)`) passed unresolved knots during Phase 1 of *recursive group* evaluation.

---

## 1. Data model additions ([01_data_model.md](../01_data_model.md))

### Recursive groups

A *recursive group* defines a finite, non-empty collection of mutually referential *values*—each a *struct-definition*, a *computation*, or a *recursive set*—keyed by unique field identifiers.

- Every *recursive group* has:
  - A syntactic *origin* identifying the `rec { ... }` definition site.
  - A sequence of *captured values* in a fixed order for that *origin*, one per outer *binding* referenced by the group (captured by value when the group is formed).
- Each *value* defined by a *recursive group* uses [sameness by origin and components](../01_data_model.md#sameness-by-origin-and-components):
  - Its *origin* is the group's *origin* paired with its field identifier (distinct entries of the same group have distinct *origins*, and *origins* of *recursive group* entries are disjoint from all other definitions).
  - Its compared components are the group's sequence of *captured values*.
- Once resolved:
  - A `_struct_nature` entry is a *struct-definition* (whose intrinsic *nature* is `_nature`) with the underlying *shape* and slot defaults supplied by [group resolution](#evaluating-a-recursive-group).
  - A `_lambda` entry has the built-in *computation nature* (`_lambda`), sharing the `param_space`, `param_defaults`, *value-ranges*, and *invocation* behavior of its resolved target *computation*.
  - A `_Set` entry is a *recursive set* (see below).

> [!Note]
> - Distinct `rec { ... }` expressions in source code have distinct *origins* and therefore produce non-*same* definitions even if their bodies are identical. Calling a pure parameterized function such as `RoseTree(u8)` twice evaluates the same `rec` *origin* with the *same* captured value `u8` and therefore yields the *same* *struct-definition*.
> - Every *struct-value* of any *struct-definition* is constructed bottom-up from already-constructed *values*, so *struct-values* and *records* never form runtime cycles.

### Recursive sets

A *recursive set* is a *value* of the built-in *recursive-set nature*, which *implements* the *set trait*.

- Every *recursive set* arises from a `_Set`-kinded entry of a *recursive group* and resolves to a target *set* `T`.
- Mathematical belonging: a *value* `v` *belongs* to a *recursive set* `S` if and only if testing `v` against `S` completes normally with `true`.
- Testing whether `v` *belongs* to `S` tests whether `v` *belongs* to `S`'s resolved target *set* `T` and has the same outcome (`true`, `false`, divergence, **panic**, or **error**).
- Two *recursive sets* are the *same* under the [recursive group](#recursive-groups) origin-and-components rule.

> [!Note]
> Defining mathematical belonging for a *recursive set* via normal completion with `true`—matching user-defined sets ([01_data_model.md](../01_data_model.md#sets)) and *predicate sets* ([03_core_language.md](../03_core_language.md#predicate-sets))—keeps unguarded or contravariant self-references free of paradox: if `R` resolves to `~R`, testing `v ∈ R` diverges so `R` is *coextensive* with `{}`; if `BadFn` resolves to `sig(x: BadFn -> {})`, testing a candidate callable triggers an undecided belonging **error** rather than a classical contradiction.

---

## 2. Execution model additions ([02_exec_model.md](../02_exec_model.md))

### Entry kinds

Each entry `k [: C_k] = rhs_k` of a `rec { ... }` expression is classified statically into one of three kinds before any expression in the group is evaluated:

- **`_struct_nature`**: `rhs_k` is syntactically a `struct { ... }` literal. A `_struct_nature` entry MUST NOT declare a `: C_k` *constraint*.
- **`_lambda`**: `rhs_k` is syntactically a lambda literal (`fn(...) => ...`).
- **`_Set`**: any other expression `rhs_k`.

> [!Note]
> Syntactic classification before evaluation is required because an entry's `: C_k` *constraint* may itself reference sibling knots (for example `eval : sig(e: Expr -> int) = ...`). A `_struct_nature` entry must be a direct `struct { ... }` literal so that the knot *itself* is the *struct-definition* rather than an alias of a separately minted *nature*. Non-set, non-struct, non-lambda *values* (such as integers or records) cannot form recursive knots and belong in ordinary `let` *bindings* outside `rec`.

### Evaluating a recursive group

Evaluating a `rec { ... }` expression resolves the *recursive group* eagerly in four phases before yielding its resulting *record*:

1. **Capture and mint:**
   - Capture every outer *binding* referenced anywhere inside the `rec` expression by value (as in *computation* capture).
   - Mint one unresolved knot *value* for each declared field identifier `k` according to its static kind (`_struct_nature`, `_lambda`, or `_Set`), each carrying `(rec_origin, k)` as its *origin* and the captured values as its compared components.
   - Bind all declared field identifiers in a fresh inner scope as *immutable* *bindings* holding their respective knot *values* (shadowing any outer *bindings* of the same names).
2. **Phase 1 — Evaluate formation descriptors:**
   - Evaluate the formation-time expressions of every entry in source order within the group scope. All formation-time evaluation MUST be *pure* (no *side-effects*), and when the *trait registry* is open MUST yield *same* descriptors across every permitted registry extension ([Registry stability of constraints](../02_exec_model.md#registry-stability-of-constraints)).
   - While Phase 1 is in progress, knot *values* MAY be passed to *pure* helpers (such as `Vec(Node)`), compared for *sameness*, placed in composite *values*, and captured by *computations*. (`_natures_in_set(S)` on a knot *struct-definition* `S` is `{S}` immediately without inspecting `S`'s slots.)
   - Performing any operation during Phase 1 that inspects the unresolved internals of a knot *value* whose *recursive group* is still in progress—*invoking* a knot *computation* or querying its `param_space`, `param_defaults`, or `result_space`; constructing a *struct-value* of a knot *struct-definition* or querying its *shape* or defaults; or evaluating `belongs`, `belongs_range`, or `_natures_in_set` on a knot *recursive set*—is an **error**.
   - For each `_struct_nature` entry `k = struct { ... }`: evaluate its slot *constraints*, slot defaults, and optional `| predicate` to form `(shape_k, defaults_k)` without minting a separate *struct-definition*.
   - For each `_Set` entry `k [: C_k] = rhs_k`: evaluate `C_k` if present (defaulting to `_Set`; MUST yield a *set*) and evaluate `rhs_k` (MUST yield a *set* `T_k`).
   - For each `_lambda` entry `k [: C_k] = fn(...) => body_k`: evaluate `C_k` if present (MUST yield a *behavioral callable constraint*: `_Callable`, `_pure_fn`, a *signature*, or an intersection (`∩`) of *behavioral callable constraints*), and form the *computation* `target_k` (evaluating its parameter *shape*, defaults, and any inline result *constraint*, without executing `body_k`).
   - Divergence, **panic**, or an **error** during Phase 1 propagates to the caller.
3. **Phase 2 — Resolve and validate structs and sets:**
   - Attach `(shape_k, defaults_k)` to each `_struct_nature` knot and target `T_k` to each `_Set` knot.
   - Validate each `_struct_nature` and `_Set` entry in source order:
     - For each `_struct_nature` entry `k`: every entry in `defaults_k` MUST *belong* to its slot's *constraint* (satisfying registry stability when the *trait registry* is open). Any validation step that requires the successful completion of its own pending validation is an **error**.
     - For each `_Set` entry `k`: the resolved *recursive set* knot `k` MUST *belong* to `C_k` (satisfying registry stability when the *trait registry* is open).
4. **Phase 3 — Resolve and validate computations:**
   - Attach `target_k` to each `_lambda` knot `k`.
   - With all `_struct_nature` shapes/defaults and `_Set` targets now resolved and inspectable, let `G` map each `_lambda` entry `j` to its declared *behavioral callable constraint* `C_j`:
     - If entry `j` declared `: C_j`, use `C_j`.
     - Otherwise, if `target_j` carries an inline result *constraint* `R_j` ([02_exec_model.md](../02_exec_model.md#forming-and-invoking-a-result-constrained-lambda)), `C_j` is the intersection of the *signatures* admitted by `target_j`'s parameter space and defaults with result *constraint* `R_j`.
     - Otherwise, `j` has no declared behavioral callable constraint (see [Unannotated recursive computations](#establishing-facts-for-recursive-definitions)).
   - For each `_lambda` entry `k` in source order that has a behavioral callable constraint `C_k`, `target_k` MUST be established to *belong* to `C_k` under the inductive assumption that each `_lambda` knot `j` with a declared constraint *belongs* to `C_j` (and satisfying registry stability when the *trait registry* is open).
5. **Yield:**
   - Once all phases succeed, yield the *record* mapping each declared field identifier `k` to its resolved knot *value*.

> [!Note]
> - Separating Phase 2 (structs and sets) from Phase 3 (computations) ensures that validating a mutually recursive function such as `eval` can inspect `Expr`'s resolved union (for `match` exhaustiveness) and `Add`/`Neg`'s resolved slots (for `e.left`, `e.right`, `e.inner`), while still preventing Phase 1 descriptor formation from observing any unresolved knot.
> - Formation-time purity applies only to evaluating the descriptors in Phase 1; the executable body of a `_lambda` entry MAY perform *side-effects* when later *invoked* unless it is constrained to `_pure_fn`.

### Establishing facts for recursive definitions

- **Inductive callable proof:**
  - Because *signatures* constrain only *invocations* that complete normally ([01_data_model.md](../01_data_model.md#signatures)), assuming `j ∈ C_j` for each constrained `_lambda` entry `j` while establishing `target_k ∈ C_k` is sound by induction on call depth and requires no termination proof.
- **Unannotated recursive computations:**
  - For a `_lambda` entry with no declared `: C_k` (and no inline result *constraint*), an analyzer MAY propose a candidate *result constraint* `R` over an argument subset `P` (for example by evaluating non-recursive branches from initial range `{}`, widening yielded *values* to their intrinsic *natures*, and verifying that the body's *value-range* under `k ∈ _make_signature(input=P, result=R)` is a *subset* of `R` with valid self-call arguments). Any `R` verified by this inductive check is a sound *value-range* over `P`; if no tighter bound is established, `_any` remains a valid conservative *value-range*.
- **Purity of recursive computations:**
  - A subset of `_lambda` entries in a *recursive group* is *pure* if, assuming `j ∈ _pure_fn` for every `j` in that subset, each corresponding `target_j` is established *pure*.
- **Belonging ranges on *recursive sets*:**
  - Evaluating `belongs_range` on a *recursive set* `S` (with target `T`) MAY track active `(S, candidates)` queries and yield `{true, false}` upon encountering a cycle or resource limit.

---

## 3. Core language & grammar additions ([03_core_language.md](../03_core_language.md), [appendix_a_lexical.md](../appendix_a_lexical.md), [appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

### Lexical addition ([appendix_a_lexical.md](../appendix_a_lexical.md))

Add `rec` to the word tokens table under "Nature, shape, lambda, and signature forms":

| Role | Spellings |
| --- | --- |
| Nature, shape, lambda, signature, and recursive group forms | `struct`, `enum`, `shape`, `fn`, `sig`, `rec` |

### Grammar additions ([appendix_b_grammar.bnf](../appendix_b_grammar.bnf))

Add `<rec-expression>` to `<brace-ended-expression>` and `<primary>`:

```bnf
<brace-ended-expression> ::= <value-block> | <braced-literal> | <struct-definition>
                           | <enum-definition> | <shape-expression> | <value-match>
                           | <rec-expression>
                           | <if-head> <expression> "else" <brace-ended-expression>

<primary> ::= IDENT | INTEGER | CHAR | STRING | "(" <expression> ")"
            | <braced-literal> | <struct-definition> | <enum-definition>
            | <shape-expression> | <value-block> | <rec-expression>
            | <if-head> <expression> "else" <expression> | <value-match>
            | <lambda-literal> | <signature-expression>

<rec-expression> ::= "rec" "{" <rec-entries> <trailing-comma> "}"
<rec-entries> ::= <rec-entry> | <rec-entry> "," <rec-entries>
<rec-entry> ::= IDENT <constraint> "=" <expression>
```

### Scope and uniqueness rules

- Field identifiers declared in `<rec-entries>` MUST be pairwise distinct.
- Every declared field identifier is in scope as an *immutable* *binding* throughout all entries of the `rec { ... }` expression, shadowing any outer *binding* of the same name.
- Outer *bindings* referenced inside `rec { ... }` are captured by value when the `rec` expression is evaluated.
- A nested `rec { ... }` expression introduces its own inner scope and may reference knots of an enclosing `rec { ... }` expression.

---

## 4. Bootstrap & static analysis additions ([04_bootstrapped_environment.md](../04_bootstrapped_environment.md), [05_static_analysis.md](../05_static_analysis.md))

- **`_natures_in_set`:** For any *struct-definition* `S` (including recursive ones), `_natures_in_set(S)` is `{S}`. For a *recursive set* `V` resolving to `T`, `_natures_in_set(V)` may traverse positive set constructors while tracking visited *recursive sets* (contributing `{}` on an already-visited positive self-edge, and `_nature` on `~` or upon reaching an analysis bound).
- **Proof floor ([05_static_analysis.md](../05_static_analysis.md)):**
  - Whenever a `_lambda` entry in a `rec { ... }` group has a declared *behavioral callable constraint* `C_k` (from `: C_k` or an inline result *constraint*), the proof floor MUST check each *signature* component of `C_k` inductively under the group's declared assumptions `G`, and MUST check `_is_pure` inductively under `j ∈ _pure_fn`.
  - For a single-entry unannotated `_lambda` in `rec { ... }`, the proof floor MUST include single-step nature widening from non-recursive branches (sufficient to infer `int` for `rec { sum = fn(n: u32) => if (n == 0) 0 else n + sum(n - 1) }.sum` without annotation).

---

## 5. Future sugar: `let rec`

> [!Note]
> This section is informational and outlines how single-entry `let rec` declarations can later desugar onto `rec { ... }` without introducing any new semantics:
>
> ```chirp
> // Explicit signature:
> let rec fib : sig(n: u64 -> u64) = fn(n: u64) =>
>     if (n <= 1) n else fib(n - 1) + fib(n - 2);
> // Desugars to:
> let fib = rec {
>     fib : sig(n: u64 -> u64) = fn(n: u64) =>
>         if (n <= 1) n else fib(n - 1) + fib(n - 2),
> }.fib;
>
> // With inline result constraint shorthand:
> let rec fib(n: u64): u64 =>
>     if (n <= 1) n else fib(n - 1) + fib(n - 2);
> // Desugars to:
> let fib = rec {
>     fib = fn(n: u64): u64 =>
>         if (n <= 1) n else fib(n - 1) + fib(n - 2),
> }.fib;
>
> // Recursive struct:
> let rec RoseTree = struct { value: int, children: Vec(RoseTree) };
> // Desugars to:
> let RoseTree = rec {
>     RoseTree = struct { value: int, children: Vec(RoseTree) },
> }.RoseTree;
>
> // Recursive set:
> let rec Json = None ∪ bool ∪ int ∪ string ∪ Vec(Json);
> // Desugars to:
> let Json = rec {
>     Json = None ∪ bool ∪ int ∪ string ∪ Vec(Json),
> }.Json;
> ```

---

## 6. Worked examples

> [!Note]
> All examples below are informational. Assume `let None = enum { none }; let none = None.none;`.

### 1. Single recursive computation

```chirp
// Explicit signature constraint:
let fib = rec {
    fib : sig(n: u64 -> u64) = fn(n: u64) =>
        if (n <= 1) n else fib(n - 1) + fib(n - 2),
}.fib;

// With inline result constraint:
let fib_inline = rec {
    fib = fn(n: u64): u64 =>
        if (n <= 1) n else fib(n - 1) + fib(n - 2),
}.fib;

// Defaulted accumulator checked inductively against an intersected signature:
let sum_acc = rec {
    sum_acc : sig(n: u32 -> int) ∩ sig(n: u32, acc: int -> int) =
        fn(n: u32, acc: int = 0) =>
            if (n == 0) acc else sum_acc(n=n - 1, acc=acc + n),
}.sum_acc;
```

### 2. Parameterized recursive structs (including helper-wrapped slots)

```chirp
// Recursive struct with default and callback slot:
let List(of: _Set) => rec {
    Node = struct {
        head: of,
        tail: Node ∪ None = none,
        on_visit: sig(node: Node) = fn(node: Node) => do {},
    },
}.Node;

List(u8) == List(0..=255); // true
List(u8) == List(char);    // false

// Passing the recursive nature directly to a pure helper `Vec(Node)`:
let RoseTree(of: _Set) => rec {
    Node = struct {
        value: of,
        children: Vec(Node),
    },
}.Node;
```

### 3. Mutual recursion across structs, sets, and computations

```chirp
let calc = rec {
    Add  = struct { left: Expr, right: Expr },
    Neg  = struct { inner: Expr },
    Expr = int ∪ Add ∪ Neg,
    eval : sig(e: Expr -> int) = fn(e: Expr) => match (e) {
        : int => e,
        : Add => eval(e=e.left) + eval(e=e.right),
        : Neg => -eval(e=e.inner),
    },
};

let term = calc.Add({
    left  = 10,
    right = calc.Neg({inner = 3}),
});
calc.eval(e=term); // 7
```

### 4. Standalone equirecursive set

```chirp
let Json = rec {
    Json = None ∪ bool ∪ int ∪ string ∪ Vec(Json) ∪ Map(key=string, val=Json),
}.Json;
```

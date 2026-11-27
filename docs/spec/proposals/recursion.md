STATUS: Needs revision

- I'm not happy with the ergonomics as-is

# Proposal: Recursion via Lexical `_self` and Open-Recursion Factories

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–5 and `00_fundamental.chirp` once adopted.
>
> **Summary of approach:**
> - **Direct self-reference via lexical `_self` (Layer 3):** Every lambda literal and `struct { ... }` literal introduces an implicit immutable binding `_self` denoting the *computation* or *struct-definition* being defined. Formation-time references to `_self` inside structural set, shape, signature, pointer, and record forms are represented as finite bound leaves in compared components, keeping every *value* acyclic while adding **zero** keywords, grammar rules, or binding/expression boundary crossings.
> - **General recursion via explicit factories (Layer 4):** Mutual recursion across separate definitions, standalone equirecursive *sets*, and recursive *structs* whose slot formation passes the unfinished *nature* to pure helper functions (such as `Vec(Self)`) are handled by ordinary *pure* bootstrap functions—`_fix_group` and its single-entry specializations `_fix`, `_make_struct`, and `_make_set`—generalizing `_make_trait(fn(Self: _nature) => ...)`. No `rec` syntax sugar is needed.

---

## 1. Data model additions ([01_data_model.md](../01_data_model.md))

### Bound self-references in compared components

A *computation* or *struct-definition* created from a literal that uses its own lexical `_self` during formation records each such self-reference as a finite *bound self-reference* leaf inside its compared components:

- Retain the existing origin-and-components structure: `(parameter_space, parameter_defaults, captured_values)` for *computations*, and `(shape, defaults)` for *struct-definitions*. The implicit `_self` binding contributes no outer capture to `captured_values`.
- A literal whose formation-time compared components contain no *bound self-reference* (including a lambda such as `sum` that uses `_self` only inside its executable body) retains its existing Chapter 1 components unchanged.
- Within corresponding component tuples from the *same* *origin*, two *bound self-reference* leaves are the *same* if and only if they designate the corresponding enclosing definition. A *bound self-reference* leaf and an independently supplied *value* are never the *same*. Other components use their existing *sameness* rules (including order independence of *enumerated sets* and *shapes*).
- Observing a finished definition's components—querying `param_space` or `param_defaults` on a finished *computation*, or inspecting or validating against the *shape* or defaults of a finished *struct-definition*—yields the actual *values* in which every *bound self-reference* designates that finished definition. Comparing components for *sameness* compares the finite *bound self-reference* leaves directly without unfolding the finished definition.

### Recursive groups and factory-defined values

A *recursive group* defines a finite, non-empty collection of mutually referential *values*—each a *struct-definition*, a *computation*, or a *recursive set*—keyed by unique field identifiers.

- Every *recursive group* is specified by:
  - A *kind record*, mapping each declared field identifier of the group to its kind selector (`_struct_nature`, `_lambda`, or `_Set`).
  - A *group factory*, which MUST be a *pure* *value producer* whose *parameter space* accepts `{ group = knot_record }` and has no *parameter defaults*.
- Each *value* defined by a *recursive group* uses [sameness by origin and components](../01_data_model.md#sameness-by-origin-and-components):
  - Its *origin* is the built-in *recursive group* constructor's origin for that kind.
  - Its compared components are the *kind record*, the *group factory*, and its field identifier.
- Once resolved:
  - A `_lambda` entry has the built-in *computation nature* (`_lambda`), sharing the `param_space`, `param_defaults`, *value-ranges*, and *invocation* behavior of its resolved target *computation*.
  - A `_struct_nature` entry is a *struct-definition* (whose intrinsic *nature* is `_nature`) with the underlying *shape* and slot defaults supplied by [group resolution](#group-resolution).

> [!Note]
> - Just as `_make_trait(...)` needs no call-site *origin* magic because each lambda literal passed as `factory` carries its own lexical *origin* and *captured values*, distinct calls passing distinct lambda literals produce non-*same* definitions, while calling a pure parameterized constructor such as `Tree(u8)` twice passes the *same* `factory` and yields the *same* *struct-definition*.
> - Every *struct-value* of any *struct-definition* (whether formed with `_self` or `_make_struct` / `_fix_group`) is constructed bottom-up from already-constructed *values*, so *struct-values* and *records* never form runtime cycles.

### Recursive sets

A *recursive set* is a *value* of the built-in *recursive-set nature*, which *implements* the *set trait*.

- Every *recursive set* arises from a `_Set`-kinded entry of a *recursive group* and resolves to a target *set* `T`.
- Mathematical belonging: a *value* `v` *belongs* to a *recursive set* `S` if and only if testing `v` against `S` completes normally with `true`.
- Testing whether `v` *belongs* to `S` tests whether `v` *belongs* to `S`'s resolved target *set* `T` and has the same outcome (`true`, `false`, divergence, **panic**, or **error**).
- Two *recursive sets* are the *same* under the [recursive group](#recursive-groups-and-factory-defined-values) origin-and-components rule.

> [!Note]
> Defining mathematical belonging for a *recursive set* via normal completion with `true`—matching user-defined sets ([01_data_model.md](../01_data_model.md#sets)) and *predicate sets* ([03_core_language.md](../03_core_language.md#predicate-sets))—keeps unguarded or contravariant self-references free of paradox: if `R` resolves to `~R`, testing `v ∈ R` diverges so `R` is *coextensive* with `{}`; if `BadFn` resolves to `sig(x: BadFn -> {})`, testing a candidate callable triggers an undecided belonging **error** rather than a classical contradiction.

---

## 2. Execution model additions ([02_exec_model.md](../02_exec_model.md))

### Forming a literal with `_self`

When a lambda literal or `struct { ... }` literal is evaluated:

- A reference to `_self` inside a lambda's executable body runs only after the *computation* has been formed; at that point `_self` evaluates to that finished *computation* *value* under the ordinary execution rules. Likewise, a `struct` or `shape` *whole-record predicate* invoked during construction or belonging tests sees the finished definition.
- During formation of a lambda's parameter *shape* and defaults, or of a `struct`'s *shape* and slot defaults:
  - Independent subexpressions are evaluated in their ordinary order, preserving *side-effects*, divergence, **panic**, and **error** behavior.
  - The enclosing `_self` MAY appear as a *bound self-reference* inside:
    - *Enumerated sets* (`{...}`),
    - *Composed sets* (`∪`, `∩`, `~`, and `\`),
    - Dereference sets (`@`),
    - *Shapes* (`shape { ... }`, both in field *constraints* and captured by the *shape*'s `| predicate`),
    - *Signatures* (`sig(...)`, in input *shapes* and *result constraints*),
    - *Predicate sets* (`{ x: D | P }`, in the domain `D` and captured by the predicate `P`),
    - *Record* literals (`{ k = ... }`, such as composite defaults), and
    - Captures of nested lambda or `struct` literals (for example via `let outer = _self;` in a `do` block), provided no *computation* capturing that unfinished reference is *invoked* before the enclosing formation completes.
  - Any other formation-time operation on an unfinished `_self`—such as passing it as an argument to a *call* (`maybe(_self)` or `Vec(_self)`), *invoking* or constructing `_self(...)`, or comparing it with `==`—is an **error** when reached.
  - Once the finite description is assembled, interpret its *bound self-references* as designating the definition being formed and run the ordinary parameter/slot default checks and [registry stability](../02_exec_model.md#registry-stability-of-constraints) checks. Any validation step that requires the successful completion of its own pending validation is an **error**. Formation yields the finished definition only after validation succeeds.

> [!Note]
> Forbidding an unfinished `_self` from escaping into arbitrary calls or `==` during formation is deliberate: because a `struct` literal's identity is determined by its evaluated `(shape, defaults)` (which may read mutable outer bindings), allowing `if (_self == prev) int else char` inside a slot constraint during formation would create a Liar's paradox on *sameness*. When a recursive `struct` needs to pass its own *nature* into pure helper functions during slot formation—such as `children: Vec(Self)`—use `_make_struct`, whose *pure*, registry-stable `factory` fixes the *nature*'s identity prior to slot evaluation.

### Group resolution (`_fix_group`)

Invoking `_fix_group(kinds=K, factory=F)` resolves a *recursive group* eagerly before returning:

1. Validate inputs: `K` MUST be a non-empty *record* whose values each *belong* to `{_struct_nature, _lambda, _Set}`, and `F` MUST be established as a *pure* *value producer* accepting `{ group = knot_record }`.
2. Mint one unresolved knot *value* for each field `k` of `K` according to `K`'s kind selector (a *struct-definition* for `_struct_nature`, a *computation* for `_lambda`, or a *recursive set* for `_Set`), each carrying `(K, F, k)` as its identifying components, and form `knot_record` mapping each `k` to its knot *value*.
3. *Invoke* `F` with `{ group = knot_record }`:
   - While resolution is in progress, knot *values* MAY be passed to pure helpers (such as `Vec(group.Node)`), compared for *sameness*, placed in composite *values*, and captured by *computations*. (Note that `_natures_in_set(S)` on a knot *struct-definition* `S` is `{S}` immediately without inspecting `S`'s slots.)
   - Performing any operation that inspects the unresolved internals of a knot *value* whose *recursive group* is still in progress—*invoking* a knot *computation* or querying its `param_space`, `param_defaults`, or `result_space`; constructing a *struct-value* of a knot *struct-definition* or querying its *shape* or defaults; or evaluating `belongs`, `belongs_range`, or `_natures_in_set` on a knot *recursive set*—is an **error**.
   - Divergence, **panic**, or an **error** during `F`'s *invocation* propagates to the caller.
4. `F` MUST yield a *record* with the exact keys of `K`. When the *trait registry* is open, fresh *invocation* of `F` on `knot_record` MUST yield *same* descriptors across every permitted registry extension ([Registry stability of constraints](../02_exec_model.md#registry-stability-of-constraints)). Validate each field `k`'s descriptor in canonical lexicographical key order:
   - When `K.k == _struct_nature`: the descriptor MUST *belong* to `shape { shape: _shape, defaults: _record }`. Every entry in `defaults` MUST name a declared field of `shape` and *belong* to that field's *constraint* (satisfying registry stability when the *trait registry* is open).
   - When `K.k == _lambda`: the descriptor MUST *belong* to `shape { constraint: _Set, target: _lambda }`. Its `constraint` `C` MUST be a *behavioral callable constraint*: `_Callable`, `_pure_fn`, a *signature*, or an intersection (`∩`) of *behavioral callable constraints*. Under the refinement `knot_record ∈ G`—where `G` is the exact *shape* mapping each `_struct_nature` key `j` to `{knot_record.j}` and each `_lambda` or `_Set` key `j` to its descriptor's `constraint`—`F`'s `target` expression for `k` MUST be established to *belong* to `C` (and satisfy registry stability when the *trait registry* is open).
   - When `K.k == _Set`: the descriptor MUST *belong* to `shape { constraint: _Set, target: _Set }`, and the knot *recursive set* (with resolved target `target`) MUST *belong* to `constraint` (satisfying registry stability when the *trait registry* is open).
5. Mark all knot *values* of the group resolved with their validated descriptors and yield `knot_record`.

### Establishing facts for recursive definitions

- Inductive callable proof:
  - Because *signatures* constrain only *invocations* that complete normally ([01_data_model.md](../01_data_model.md#signatures)), assuming `_self ∈ C` while establishing that a `_self`-referencing lambda literal *belongs* to a *behavioral callable constraint* `C` (whether at a constrained binding `let f: C = ...` or in any later `c ∈ C` check) is sound by induction on call depth and requires no termination proof.
  - Likewise, in `_fix_group`, assuming `knot_record ∈ G` while establishing `target ∈ C` is sound by induction on call depth.
- Unannotated `_self` *value-ranges*:
  - For an unannotated lambda literal referencing `_self`, an analyzer MAY propose a candidate *result constraint* `R` over an argument subset `P` (for example by evaluating non-recursive branches from initial range `{}`, widening yielded *values* to their intrinsic *natures*, and verifying that the body's *value-range* under `_self: _make_signature(input=P, result=R)` is a *subset* of `R` with valid self-call arguments). Any `R` verified by this inductive check is a sound *value-range* over `P`; if no tighter bound is established, `_any` remains a valid conservative *value-range*.
- Purity of recursive computations:
  - A lambda literal referencing `_self` is *pure* if its body is established *pure* under the assumption that `_self ∈ _pure_fn`.
  - A subset of `_lambda` entries in a *recursive group* is *pure* if, assuming `knot_record.j ∈ _pure_fn` for every `j` in that subset, each corresponding `target` is established *pure*.
- Belonging ranges on *recursive sets*:
  - Evaluating `belongs_range` on a *recursive set* `S` (with target `T`) MAY track active `(S, candidates)` queries and yield `{true, false}` upon encountering a cycle or resource limit.

---

## 3. Core language additions ([03_core_language.md](../03_core_language.md))

### Lexical `_self`

Every lambda literal (`fn(...) => ...`, including `let f(...) => ...`) and every `struct { ... }` literal introduces an implicit *immutable* *binding* named `_self`:

- Inside a lambda literal, `_self` denotes the *computation* defined by that literal.
- Inside a `struct { ... }` literal, `_self` denotes the *struct-definition* defined by that literal.
- Scope: `_self` covers the entire literal, including parameter or slot *constraints*, defaults, and `| predicate` invariants.
  - A nested lambda literal or `struct { ... }` literal introduces its own `_self`, shadowing the outer `_self`.
  - A `do` block, `shape { ... }` expression, *signature* expression (`sig(...)`), or *predicate set* (`{ x: D | P }`) preserves the surrounding `_self` without rebinding it (even when its invariant or predicate is modeled internally as a *computation*).
  - An ordinary local *binding* (such as `let outer = _self;`) can alias an outer `_self` for capture by a nested lambda or `struct` literal.
  - Referencing `_self` outside any enclosing lambda or `struct { ... }` literal is an **error**.

> [!Note]
> `_self` already lexes as an implementation-reserved identifier ([appendix_a_lexical.md](../appendix_a_lexical.md#identifiers-and-word-tokens)), so this design adds zero keywords and zero grammar productions to Appendix A or Appendix B, and cannot shadow user-defined `Self` or `self` parameters in `_make_trait` definitions.

---

## 4. Bootstrapped environment & static analysis additions

### Bootstrap factories ([04_bootstrapped_environment.md](../04_bootstrapped_environment.md))

`00_fundamental.chirp` exposes `_fix_group` along with three single-entry convenience factories:

```chirp
// General mutual-recursion factory primitive.
let pub _fix_group = _import(key="compute.fix_group", format="__chirp_boot");

// Single recursive computation factory:
// - `space` MUST be a behavioral callable constraint.
// - `factory` MUST belong to `_pure_fn ∩ sig(self: space -> space)`.
// - `result_space` of `_fix` for singleton `{space}` is `space`.
let pub _fix(space: _Set, factory: _pure_fn) =>
    _fix_group(
        kinds   = { self = _lambda },
        factory = fn(group) => {
            self = {
                constraint = space,
                target     = factory(self=group.self),
            },
        },
    ).self;

// Single recursive struct-definition factory (allows passing `Self` to pure helpers like `Vec(Self)`):
// - `factory` MUST belong to `_pure_fn ∩ sig(Self: _nature -> _shape)`.
// - `defaults` MUST belong to `_pure_fn ∩ sig(Self: _nature -> _record)`.
let pub _make_struct(
    factory:  _pure_fn,
    defaults: _pure_fn = fn(Self: _nature) => {},
) =>
    _fix_group(
        kinds   = { Self = _struct_nature },
        factory = fn(group) => {
            Self = {
                shape    = factory(Self=group.Self),
                defaults = defaults(Self=group.Self),
            },
        },
    ).Self;

// Standalone recursive set factory:
// - `constraint` defaults to `_Set`.
// - `factory` MUST belong to `_pure_fn ∩ sig(Self: constraint -> _Set)`.
let pub _make_set(
    factory:    _pure_fn,
    constraint: _Set = _Set,
) =>
    _fix_group(
        kinds   = { Self = _Set },
        factory = fn(group) => {
            Self = {
                constraint = constraint,
                target     = factory(Self=group.Self),
            },
        },
    ).Self;
```

> [!Note]
> An implementation MAY provide `_fix`, `_make_struct`, and `_make_set` directly as `__chirp_boot` intrinsics with equivalent behavior so that `result_space` on `_fix(space=S, factory=...)` immediately reports `S` without interprocedural analysis through wrapper lambdas.

### `_natures_in_set` and proof floor ([04_bootstrapped_environment.md](../04_bootstrapped_environment.md), [05_static_analysis.md](../05_static_analysis.md))

- `_natures_in_set`: For any *struct-definition* `S` (including recursive ones), `_natures_in_set(S)` is `{S}`. For a *recursive set* `V` resolving to `T`, `_natures_in_set(V)` may traverse positive set constructors while tracking visited *recursive sets* (contributing `{}` on an already-visited positive self-edge, and `_nature` on `~` or upon reaching an analysis bound).
- Proof floor ([05_static_analysis.md](../05_static_analysis.md)):
  - For unannotated `_self` lambdas, the proof floor MUST include single-step nature widening from non-recursive branches (sufficient to infer `int` for `fn(n: u32) => if (n == 0) 0 else n + _self(n - 1)` without annotation).
  - Whenever a *behavioral callable constraint* `C` is tested against a `_self` lambda (or declared in `_fix` / `_fix_group`), the proof floor MUST check each *signature* component of `C` inductively under `_self ∈ C` (or `group ∈ G`), and MUST check `_is_pure` inductively under `_self ∈ _pure_fn`.

---

## 5. Worked examples

> [!Note]
> All examples below are informational. Assume `let None = enum { none }; let none = None.none;`.

### 1. Direct self-recursion via `_self` (common single-item cases)

```chirp
// Unannotated self-recursive computation (`int` inferred by nature-widening floor):
let sum(n: u32) =>
    if (n == 0) 0 else n + _self(n - 1);

// Defaulted accumulator checked inductively against an intersected signature:
let sum_acc : sig(n: u32 -> int) ∩ sig(n: u32, acc: int -> int) =
    fn(n: u32, acc: int = 0) =>
        if (n == 0) acc else _self(n=n - 1, acc=acc + n);

// Capturing outer `_self` across a nested lambda:
let make_callback() => do {
    let outer = _self;
    fn() => outer
};
make_callback()() == make_callback; // true

// Parameterized recursive struct with pointer and callback slots:
let List(of: _Set) => struct {
    head: of,
    tail: _self ∪ None = none,
    on_visit: sig(node: _self) = fn(node: _self) => do {},
};

List(u8) == List(0..=255); // true
List(u8) == List(char);    // false
```

### 2. Helper-wrapped recursive struct via `_make_struct`

```chirp
// Passing `Self` into a pure container constructor `Vec(Self)`:
let RoseTree(of: _Set) => _make_struct(
    fn(Self: _nature) => shape {
        value: of,
        children: Vec(Self),
    },
);
```

### 3. Mutual recursion across structs, sets, and computations via `_fix_group`

```chirp
let calc = _fix_group(
    kinds = {
        Add  = _struct_nature,
        Neg  = _struct_nature,
        Expr = _Set,
        eval = _lambda,
    },
    factory = fn(group) => {
        Add = {
            shape    = shape { left: group.Expr, right: group.Expr },
            defaults = {},
        },
        Neg = {
            shape    = shape { inner: group.Expr },
            defaults = {},
        },
        Expr = {
            constraint = _Set,
            target     = int ∪ group.Add ∪ group.Neg,
        },
        eval = {
            constraint = sig(e: group.Expr -> int),
            target     = fn(e: group.Expr) => match (e) {
                int       => e,
                group.Add => group.eval(e=e.left) + group.eval(e=e.right),
                group.Neg => -group.eval(e=e.inner),
            },
        },
    },
);

let term = calc.Add({
    left  = 10,
    right = calc.Neg({inner = 3}),
});
calc.eval(e=term); // 7
```

### 4. Standalone equirecursive set via `_make_set`

```chirp
let Json = _make_set(
    fn(Self: _Set) =>
        None ∪ bool ∪ int ∪ string ∪ Vec(Self) ∪ Map(key=string, val=Self),
);
```

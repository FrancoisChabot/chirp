# First-class parameter spaces and the `->` signature operator

Status — READY.

Introduce a first-class *parameter space* expression `( ... )` (with `()` as the empty parameter space) and a right-associative binary `->` operator that constructs a *signature* from a default-free parameter space and a result constraint.

```chirp
// Before:
let cb: fn((pos v: u8) -> string) = foo;
let curried: fn((pos x: int) -> fn((pos y: int) -> int)) = make_adder;
let nullary: fn(()) = noop;

// After:
let cb: (pos v: u8) -> string = foo;
let curried: (pos x: int) -> (pos y: int) -> int = make_adder;
let nullary: fn(()) = noop;

// Shared parameter spaces factored into bindings:
let BinaryInt = (pos left: int, pos right: int);
let IntOp = BinaryInt -> int;
let IntCmp = BinaryInt -> bool;
let IntSink = fn(BinaryInt);

// Parameter spaces with defaults (for callables, wrappers, and structs):
let PointParams = (pos x: int = 0, pos y: int = 0 | x != y);
```

## Value model: `_param_space`

A parameter-space expression `( ... )` evaluates to a *value* of a new built-in *nature* `_param_space` (non-set) bundling the three parameter-side components already shared by *computations*, *struct-definitions*, and the *callable trait* ([Callable](../../spec/01_data_model.md#callable)):

- `shape`: a `_shape` (declared field names, field *constraints*, and optional whole-record predicate `| pred`).
- `order`: a `_seq` of distinct `_label` values naming the `pos`-marked parameters in source order (`[]` when none are marked).
- `defaults`: a `_record` mapping each defaulted parameter name to its default *value* (each default *value* MUST *belong* to its field's *constraint*; `_empty_record` when no defaults are present).

Two `_param_space` *values* are the *same* if and only if their `shape`, `order`, and `defaults` are pairwise the *same*.

- `()` denotes the empty `_param_space` (`shape = has {}`, `order = []`, `defaults = _empty_record`).
- `_param_space` does NOT implement `_Set` (a parameter space with defaults has no natural set-belonging relation).

### Constructing signatures with `->` and `fn(P)`

- **`lhs -> rhs`** constructs a value-producing *signature* (`_signature`):
  - `lhs` MUST evaluate to a `_param_space` whose `defaults` is `_empty_record`. Passing a non-`_param_space` or a `_param_space` that contains any defaults is an **error**.
  - For a fixed result, `rhs` MUST evaluate to a *set* (`_Set`).
  - Yields the *signature* with `lhs.shape`, `lhs.order`, and the result declaration.
- **Procedure signatures**: `fn(P)` (where `P` is a `_param_space` expression with empty defaults, including `fn(())` and `fn((pos x: int))`) constructs the corresponding procedure *signature* (no result declaration). Passing a `_param_space` with defaults to `fn(P)` is an **error**.
- A helper such as `_strip_defaults(pos p: _param_space)` (yielding a `_param_space` with `_empty_record` defaults) can bridge a defaulted parameter space into `->` or `fn(P)` when needed.

### How lambdas and structs fit into this model

Lambdas and structs share the exact `(shape, order, defaults)` triple carried by `_param_space`:

- **`_Callable` unification**: The existing `param_space`, `param_defaults`, and `param_order` operations on `_Callable` ([Callable](../../spec/01_data_model.md#callable)) correspond directly to the three components of a `_param_space` and can be unified or exposed alongside a single `params(pos self) -> _param_space` query.
- **Programmatic lambdas and decorators**: A constructive factory `_make_lambda(params=P, body=fn(args) => ...)` lets a lexically bound `args` record receive the completed arguments while reusing `P`'s exact parameter names, *constraints*, `pos` order, and defaults—for example, forwarding `_Callable.params(f)` to build a transparent wrapper around an arbitrary *callable* `f`.
- **Constructive structs**: `_make_struct` can accept a `_param_space` directly instead of separate `shape`, `order`, and `defaults` arguments.

**Why `P => body` is not a binary lambda operator**: A lambda body needs lexically known parameter names at parse and capture-analysis time to distinguish parameter references from outer bindings captured by value. When `P` is an arbitrary expression (a binding, function argument, or conditional), `P => x + y` cannot know that `x` and `y` are parameters. Surface lambdas therefore remain `fn(...) [: R] => ...` and `fn(...) [: R] { ... }`.

## Syntax and grammar

Because `match` arms use set-only `=>` ([Conditional evaluation and iteration](../../spec/03_core_language.md#conditional-evaluation-and-iteration)), `->` is free to act as a binary operator inside `<disjunction>` without ambiguity in `match` selectors such as `(pos x: int) -> int => ...`.

### Parameter-space expressions vs. parenthesized expressions

Parentheses in `<primary>` serve both grouping (`"(" <expression> ")"`) and parameter-space literals. To keep `(expr)` unambiguous and avoid assignment-in-condition typos:

- `()` — empty parameter space.
- `(pos x [ : C ] [ = d ], ...)` — starts with contextual `pos` followed by `IDENT` (unambiguous, since `pos IDENT` cannot begin an expression; `(pos)` alone remains the parenthesized identifier `pos`).
- `(x: C [ = d ], ...)` — starts with `IDENT ":"` (`:` is not a binary expression operator).
- `(x, y, ...)` — two or more parameters separated by `,` (`,` is not an expression operator).
- `(x | pred)` — single parameter followed by `|` (`|` is not a binary expression operator).

Two single-item forms are deliberately excluded as parameter spaces:

- `(x)` MUST remain the parenthesized expression `x` so that `(P) -> int` evaluates `P` rather than declaring a parameter named `P`. Write `(x: _any)` for a single non-positional parameter constrained to `_any`.
- `(x = 0)` MUST remain a syntax error rather than parsing as `(x: _any = 0)`, so accidental assignment-in-condition typos like `if (x = 0)` stay clean syntax errors. Write `(x: _any = 0)` or `(pos x = 0)`.

```bnf
<param-space>        ::= "(" ")"
                       | "(" <param-space-items> <record-tail> ")"
<param-space-items>  ::= <param-space-item>
                       | <param-space-item> "," <param-space-items>
<param-space-item>   ::= "pos" IDENT <constraint> <default>
                       | IDENT ":" <expression> <default>
                       | IDENT <default>   /* only when followed by "," or "|" */
```

With `<signature-expression>` narrowed to procedure signatures `fn(<expression>)` (or `fn(<param-space>)`), `fn((...) -> R)` is replaced by `(...) -> R`.

### Precedence and associativity of `->`

`->` is **right-associative** so curried signatures read without parentheses:

```chirp
(pos x: int) -> (pos y: int) -> int
// parses as:
(pos x: int) -> ((pos y: int) -> int)
```

Place `->` **looser than set algebra (`∪`, `\`, `∩`) and tighter than `|>` and comparisons (`==`, `∈`, ...)**:

```bnf
<pipe>      ::= <sig-arrow> | <pipe> "|>" <sig-arrow>
<sig-arrow> ::= <union> | <union> "->" <sig-arrow>
```

Consequences:

- `(pos self: Self) -> _Cursor ∩ _Dereferenceable` parses as `(pos self: Self) -> (_Cursor ∩ _Dereferenceable)`.
- `(pos x: int) -> int ∪ string` parses as `(pos x: int) -> (int ∪ string)`.
- `add ∈ (pos self: Self, pos rhs: rhs_domain) -> _any` parses as `add ∈ ((pos self: Self, pos rhs: rhs_domain) -> _any)`.
- `fn(x: int): (y: int) -> int => ...` works in `<result-constraint-expr>` without extra parentheses.
- Intersecting a signature with another set requires parentheses around the signature:
  - `predicates ∩ ((pos left: Self, pos right: Self) -> bool)`
  - `((a: int) -> int) ∩ ((a: int, b: int) -> int)`

> [!Note]
> Placing `->` tighter than `∪`/`∩` would invert that tradeoff: `predicates ∩ (pos x: Self) -> bool` would need no parentheses, while `(pos self: Self) -> (_Cursor ∩ _Dereferenceable)` would. Binding looser than `∪`/`∩` matches standard function-arrow precedence and avoids silently splitting compound return constraints.

## Dependent result constraints

When the left-hand side of `->` is a syntactic `<param-space>` literal (with no defaults), its parameter names are in lexical scope in the right-hand side, and any free reference to them forms a dependent result declaration (matching [Dependent result syntax](../../spec/03_core_language.md#dependent-result-syntax)):

```chirp
let Keep = (T: _nature, x | x ∈ T) -> T;
let Adder = (pos x: int) -> (pos y: int) -> { z: int | z == x + y };
```

When the left-hand side is any other expression (such as a binding `P` or a parenthesized `((T: _nature))`), `->` evaluates both operands in the surrounding scope and forms a fixed result declaration.

> [!Note]
> Syntactic scoping on literal left-hand sides trades strict referential transparency (if an outer binding `T` exists, `(T: _nature) -> T` is dependent while `let P = (T: _nature); P -> T` refers to the outer `T`) in exchange for concise dependent and curried-dependent signature syntax symmetric with `: R` on lambdas.

## Alternative considered: parameter spaces as procedure signatures (no defaults)

If defaults were omitted from `( ... )`, standalone `( ... )` and `()` could evaluate directly to procedure `_signature`s without introducing a `_param_space` *nature*, eliminating the need for `fn(P)`. That alternative is simpler if defaults are not needed on first-class parameter spaces, at the cost of not unifying `_Callable`'s parameter metadata (`param_space`, `param_defaults`, `param_order`) or supporting programmatic lambda/struct construction from a single parameter-space value.

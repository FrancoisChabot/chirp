# Chirp

This document is a very condensed guide of everything a developer needs to know about chirp in order to start working with it. It's not going to go into every subtle detail and implication, but should be enough to hit the ground running.

# Mindset: Sets all the way down

The idea behind Chirp is to leverage as much set theory as practical, without losing sight of the fact that we're programming computers. As such, Chirp provides you with sets and set accessories, and encourages you to structure your programs around set operations. For example:

```chirp
// Sets make for really nice matching syntax.
let fizz = { x:int | x % 3 == 0 };
let buzz = { x:int | x % 5 == 0 };

for (v ∈ 1 ..= 100) {
    let out = match (v) {
        fizz ∩ buzz => "fizzbuzz",
        fizz => "fizz",
        buzz => "buzz",
        _any => v
    };

    _print(out);
}

// Or how about this:
let safe_div(num: int, dem: int \ {0}) => num / dem;
```

And we do mean **all the way** down. Traits are sets of values that implement them. Memory blocks are ranges, which are a category of sets in their own right, between two pointers (e.g. `ptr_from ..= ptr_to` is treated the same way as `1 ..= 100`).

# Nomenclature notes

- Chirp separates traditional types into separate notions of **nature** (what a value *is*) and **constraint** (what an expression/variable can produce/hold). Because of this, we intentionally avoid using the word *type* for either in order to avoid confusion.
- Sets are at the core of chirp, but "member" is a loaded word in programming languages. So we instead use "belongs" to represent whether a value is a member of a set.
- Names prefixed with an underscore (`_`) are just regular identifiers like `foo` or `var` that belong to the chirp interpreter itself.
- Chirp also defines a few frequently-used identifiers (e.g. `bool`, `true`, `false`, `int`, `string`, etc...) to make reading code easier. See the [sample bootstrap](../../lib/chirp/boot/00_fundamental.chirp).
- Don't be scared of the unicode operators like `∈` or `∩`, there are ASCII fallbacks (listed in the lexical section).


# Execution model

Dynamic Chirp evaluates code on demand. It still infers and propagates constraints, but it can check an assignment by testing the actual value against the binding's constraint. A failed check traps when the assignment executes.

Static Chirp must establish that execution cannot encounter an **error**. For an assignment, that means proving that the expression’s constraint is a subset of the binding’s constraint. A membership test that selects a match arm can still run at runtime.

A **panic** traps in Dynamic Chirp and terminates the program in Static Chirp. A **semantic obligation** is a condition an implementation must uphold. Dynamic Chirp traps if it observes a contradiction. Static Chirp may assume the obligation holds, and violating it has undefined behavior. See the [spec introduction](../spec/00_introduction.md#errors).

# Value/Nature model

Every *value* has one immutable intrinsic *nature*. That is, a 1 is a 1, regardless of how it's stored in memory. That nature is `int`, the nature shared by all integers. The compiler will pick the most appropriate representation at compile-time. That may sound like asking a lot out of the compiler, but in practice, you'll find that writing code that emits to a predictable layout isn't much different than traditional systems-level languages.

A concrete example should make this straightforward:

```chirp
// The prelude defines u8 as 0..=255.
let some_value : u8 = 12;
```

- The `12` expression has the value of the integer `12` which is of *nature* `int`.
- The *constraint* of that expression, that is the set of values it may have, is `{12}`.
- The *constraint* of the `some_value` binding is `u8`, the set of all integers between 0 and 255, inclusively.
- The assignment is valid because `{12}` is a subset of `u8`.
- Every nature is itself a value (belonging to the `_nature` nature) and can be used as a binding *constraint* (e.g. `let v : int = 4`).

# Traits

A trait has an interface factory, a lambda that takes a nature and yields a struct-definition. The first interface lookup for a trait and nature runs the factory. Later lookups and registration reuse the resulting struct-definition in that environment. To implement a trait for a nature, register a struct-value of that interface. Its implementation applies to every value of the nature.

```chirp
let addition = trait(Self) {
    zero: Self,
    add: fn((left: Self, right: Self) -> Self),
};

impl addition for int {
    zero = 0,
    add(left: int, right: int) => left + right,
}

let z = addition[int].zero;
```

Traits use sameness by origin and components. Two traits are the same when their origins match and their interface factory lambdas are the same.

By convention, all traits that chirp provides are assigned `_PascalCase` identifiers.

# Sets

## Set as a trait

Being a *set* is a trait. That trait is accessible via the `_Set` symbol. This means that many different natures can participate in all set operations:

- Enumerated sets
- Predicate-based sets
- Composed sets
- Ranges
- Traits
- even Natures themselves
- Values of user-defined natures (when they implement the `_Set` trait, of course)
- and more

All of them are recognized as sets. Or, as we'd write it in chirp, `v ∈ _Set` is `true` for all of them.

The set trait requires two side-effect-free operations. `belongs` is a predicate over the set and one candidate. It cannot capture a mutable binding by reference. Given a set of candidates, `belongs_range` returns `{true}`, `{false}`, or `{true, false}` on normal completion. Neither operation may read a mutable binding through a by-reference capture, even through a helper. For each candidate in the supplied set, the range includes the Boolean answer to whether it belongs in that registry state, even if testing it would diverge. It may include additional outcomes.

Both operations can consult the trait registry. During staging you can test whether a nature lacks an implementation and use the answer to decide what to register. Once a nature implements a trait, it always implements it.

Suppose a plugin loader tests whether a value belongs to `~T`. It can branch on that answer while plugins are still registering implementations. To store the value in a binding or slot constrained to `~T`, first finish registering implementations of `T` and call `_seal_trait(T)`. That closes `T` for every nature in this environment. Other traits remain open. Freezing the environment for compilation closes the entire registry, so code that first needs this guarantee in compiled Chirp can skip the early seal.

## Creating sets

### Enumerated sets

```chirp
let some_values = {1, 2, 3};
let heterogeneous_values = {1, 2, "hello"};
```

### Predicate-based sets

```chirp
let even_values = {x : int | x % 2 == 0};
let foos = {x | foo(x)}; // Only valid if foo() accepts any value
```

A constructed set tests its candidate against a one-field shape. For `even_values`, the field is `x`, its constraint is `int`, and its invariant is `x % 2 == 0`. The test checks the field constraint first. If it succeeds, the invariant runs with the candidate bound to `x`. Two constructed sets are the same exactly when their defining shapes are the same.

### Composed sets
```chirp
let fizz = {x : int | x % 3 == 0};
let buzz = {x : int | x % 5 == 0};

let fizz_or_buzz = fizz ∪ buzz;
let fizz_and_buzz = fizz ∩ buzz;
let fizz_but_not_buzz = fizz \ buzz;
```

`~buzz` is the set of all values that do not belong to `buzz`. Testing a value against it tests `buzz` once and negates the answer. Difference is shorthand, so `fizz \ buzz` is the same set as `fizz ∩ (~buzz)`. Union and intersection test their operands from left to right and short-circuit. If testing `D` always diverges, testing a value against `D ∪ _any` diverges even though every value belongs to the union.

### Ranges and comparison sets

Ranges use `..` (exclusive on the upper bound) and `..=` (inclusive) between two values of the same nature, or a prefix ordering operator (`<`, `<=`, `>`, `>=`) against a single bound. This works with any value whose nature implements the `_Orderable` trait. Prefix `==b` and `!=b` construct `{b}` and `~{b}` for any value `b`.

```chirp
let percentages = 0 ..= 100;
let adult_age = >=18;
let nonzero_int = int ∩ !=0;
3 ∈ (3 .. 3);   // false
3 ∈ (3 ..= 3);  // true
```

Belonging to an ordered range requires the same nature as the bound(s). A reversed two-bound range is empty.

Test whether a value belongs to `_range` before passing it to `_describe_range`. The result has `lower` and `upper` fields. Each endpoint is either `_empty_record` or a record with `value` and `inclusive` fields. For example, `_describe_range(>=18)` yields `{lower={value=18, inclusive=true}, upper=_empty_record}`.

## Using sets

### Checking if a value belongs to a set
```chirp
let test_result_a = some_value ∈ some_set;
``` 

The *constraint* of `expr ∈ s_expr` is always a subset of `{true, false}`. 

## Natures as sets

Every nature acts as a set of all values of that nature.

`_nature_kind(n)` classifies a nature as `_NatureKind.builtin`, `_NatureKind.structure`, `_NatureKind.enumeration`, or `_NatureKind.minted`. To classify the nature of a value `v`, pass `_nature_of(v)`.

```chirp
3 ∈ _nature_of(2); // true
```

## Traits as sets

Every trait acts as a set of all values whose nature implements that trait.

```chirp
{1, 2, 3} ∈ _Set; // true
```

## Singleton sets

Write `{v}` for the set containing exactly `v`. For example, `1 ∈ {1}` is true, `1 ∈ _Set` is false, and `1 ∈ 1` is an error. An exact-value constraint uses the same braces, as in `let x: {1} = 1;`.

In a match, every arm selector is a set: write `{v} => ...` (or `==v => ...`) to select a single value, `S => ...` to select any member of `S`, and `.L => ...` to match an enum-value with symbol `L`.

```chirp
let zero = 0;
let nonzero = int \ {zero};
let small = {1, 2};

let describe(v) => match (v) {
    {zero} => "zero",
    small => "one or two",
    {small} => "the set {1, 2}",
    _any => "other"
};
```

## The `_any` set

Every possible value belongs to the `_any` set.

## Comparing sets

Sameness (`==`) requires the same nature and agreement under that nature’s built-in implementation of the sameness trait. Every nature automatically receives a fixed, non-overridable implementation that is reflexive, symmetric, and transitive. For enumerated sets, reordering or repeating entries preserves sameness.

Because "being a set" is a trait, and not an identity, it's possible to have two different values representing the same set. Enumerated, constructed and range sets each have their own nature. So:

- `1 == {1}` is `false`
- `{1} == {{1}}` is `false` 
- `{1, 2, 3} == 1..=3` is `false` 
- `{1, 2, 3} == {3, 2, 1}` is `true` 

Similarly, since `∈` only tests belonging, not equivalence, `1 ∈ {{1}}` is false. The only element of `{{1}}` is the value `{1}`, and `1 == {1}` is false.

In v0.1, public set-comparison operators (`⊆`, `⊂`, and `_coextensive`) are deferred; inclusion and coextensiveness remain mathematical relations used internally by the language (for example, when checking whether a function belongs to a signature).

# Expressions

A value context requires exactly one value whenever evaluation returns normally. Evaluation can also diverge. A call in statement position can finish without a value or yield a value that is discarded.

An expression's properties include

- its *constraint*, a set containing every value it may yield
- whether it can cause side effects
- whether it is guaranteed to terminate

All of these properties are conservative approximations. An expression is guaranteed never to yield a value outside its constraint, but its constraint may contain values that the expression can never actually yield. 

# Statements

A statement context requires no result. For example, the assignment statement `target = expr` requires a value from its right-hand side and completes without yielding one.

Any expression can also be used as a statement, in which case it is evaluated for its side effects and its result is discarded.

Chirp modules and code blocks (see below) are lists of statements. Statements do not include a trailing semicolon on their own; instead, semicolons terminate each entry in a statement list. Statements that end with a closing curly brace and are *unambiguously* not expressions (e.g. `for` loops) can omit the semicolon.

In a code block, omitting the `;` on a final expression causes the block itself to yield that value.

# Code blocks

Because naked curly braces in expression position are reserved for set and record literals, standalone code blocks are introduced with `do { ... }`. Direct `{ ... }` blocks are used as *control bodies* on `if`, `else`, `while`, `for`, lambdas, and named functions.

Blocks that finish with an expression without a semicolon yield that value; they are statements otherwise.

```chirp
let foo() {
    //...
}

let bar = do {
    let a = 1;
    a + 2
};
```

# Bindings

`let var_name [: init_constraint] = expr;`
`let mut var_name : init_constraint = expr;`

You can bind the result of an expression to an identifier using a `let` statement, with `mut` to denote that the value in the binding is subject to change. Immutable bindings may omit their constraint (which is inferred from `expr`'s constraint). Mutable bindings—including `mut` items in destructuring declarations—must always declare an explicit `: init_constraint`.

- `let var_name = expr;` — `init_constraint` is implicitly `expr`'s constraint.
- `let mut x: int = 12;` — `x` may hold any `int` across reassignments. Explicit singleton constraints (such as `let mut x: {12} = 12;`) and `_any` are also valid. Omitting `: C` on a `mut` binding (e.g. `let mut x = 12;`) is a syntax error.

## Modules

`_import("./math")` loads `math` or `math.chirp` relative to the file containing the call and returns a record of its visible `pub` bindings. `_import("std/string")` loads the string module from the configured standard library. Imports of the same canonical path share one successful initialization.

Use `let pub` for a module export. Adding `final` protects the name within its lexical scope. An importer can still use the same name for a local binding. Register or exclude a trait implementation from the module that defined the trait or the implementing nature.

## Constraints

- Identifiers may be *constrained* to a *set* of values that they can hold. 
- Constraints are evaluated as garden-variety expressions with the implicit requirement that these expressions yield a set.

```chirp
// Just to illustrate that constraints are regular expressions.
let make_range(from: int, to: int) => from ..= to;

// These all mean the *exact* same thing.
let mut value_a : u8                             = 32;
let mut value_b : 0 ..= 255                      = 32;
let mut value_c : make_range(from=0, to=255)     = 32;
```

## Binding reassignment

`binding = expr`

- This changes the current value of the binding to the one yielded by evaluating `expr`. 
- Dynamic Chirp can test the assigned value for membership. Static Chirp must establish that the constraint of `expr` is a subset of the binding’s declared constraint.
- If you think you know better than the static analyzer (which is likely at times), you can always guide its hand using `_promise()`, the axiom injector.

```chirp
let tmp = complicated_stuff(a=3, b=12, c="allo toi");

// let mut small : u8 = tmp; // Static Chirp rejects this if tmp's constraint isn't provably ⊆ u8

_promise(tmp ∈ u8);

let mut small_2 : u8 = tmp; // OK! tmp ∈ u8 is now established
```

`_promise()` is always checked, and terminates the program if the predicate is false. In exchange, the static analyzer takes the predicate as established from that point on, refining the constraints of the bindings involved.

If the analyzer can prove the predicate finishes and returns true, the check can be optimized away. A promise that's provably false at a reachable point leads to a compilation error.


## Bindings as expressions

A binding's identifier is an *expression*, with the binding's constraint serving as that expression's *constraint*. The constraint applied when using a binding's identifier as an *expression* is subject to flow-sensitive refinement, but will always be a subset of init_constraint.

```chirp
let x : {true, false, 3} = foo();

if (x) { bar(); } // can't do that. the constraint of x is not a subset of {true, false}

if (x != 3) {
    if (x) { bar(); } // no problem
}
```

# Lambdas and named functions

- `fn(arg, ...) [: constraint] { ... }` or `fn(arg, ...) [: constraint] <control-flow>` (control body)
- `fn(arg, ...) [: constraint] => statement` (arrow body)
- `let [pub] [final] name(arg, ...) [: constraint] { ... }` (named function with control body; trailing `;` optional)
- `let [pub] [final] name(arg, ...) [: constraint] => statement;` (named function with arrow body; trailing `;` required)

Where `arg` is:
- `id [: constraint] [= default]`

All lambdas share one nature. A lambda’s parameter space is a shape with one field per parameter, paired with a record of any parameter defaults. For `fn() => ...` the parameter space is `has {}`. An omitted constraint admits any value (`_any`). A parameter list may end with a `| predicate` whole-record invariant over its parameters. An optional inline `: constraint` limits the value yielded on normal completion. If it refers to a parameter, it runs once after the body using the admitted arguments and the return registry state. Otherwise it runs once when the lambda is formed. A call supplies arguments by name, filling any omitted parameters with their defaults, and the resulting argument record must belong to the parameter space. The body sees each parameter as an immutable binding.

Functions are just regular bindings with a lambda assigned to them.

```chirp
let square(pos x: int): int => x * x;
```

## Calling lambdas

Calls in Chirp use named arguments by default. To opt a parameter (or struct slot) into positional calling, prefix it with the contextual modifier `pos`. Calls may supply positional arguments followed by named arguments, and the left-associative pipe operator (`|>`) prepends its left-hand value as the first positional argument:

```chirp
let add(pos a: int, pos b: int, c: int = 0) => a + b + c;
let inc(pos x: int, step: int = 1) => x + step;

add(a=1, b=2, c=3);  // good
add(a=1, b=2);       // good: c defaults to 0
add(b=1, a=2);       // also good: order does not matter
add(1, 2);           // good: positional a=1, b=2, defaulted c=0
add(1, a=0);         // good: a=0 reserved by name, positional 1 goes to b

square(5);           // good: positional parameter `x`
inc(5);              // good: positional parameter `x` (`step` defaults to 1)
inc(5, step=2);      // good
5 |> inc(step=2) |> square; // 49: pipe passes lhs as first positional argument
1 |> add(2);         // 3: pipe prepends 1 before 2
```

A signature marks which parameters callers may pass positionally with `pos` (for example, `fn((pos v: u8) -> string)`). Any matching callable must agree on the positional order for those parameters while remaining free to accept additional defaulted parameters.

## Signatures (function constraints)

You can define the set of callables with a given input shape, positional order, and optional result constraint using `fn((...) [-> R])`:

```chirp
let callback = fn((pos v: u8) -> string);
let report(pos v: int) { _print(v); }

let foo(pos v: int) => "hello!";
let cb: callback = foo; // u8 ⊆ int and {"hello!"} ⊆ string
report(3);              // may finish without a value in statement position
```

A signature carries no defaults of its own, though matching callables may have extra defaulted slots. To require a callable that accepts both `add(a=1, b=2)` and `add(a=1, b=2, c=3)`, intersect the two signatures: `fn((a: int, b: int) -> int) ∩ fn((a: int, b: int, c: int) -> int)`.

For any set of valid arguments, the result space contains every value the body can yield for those arguments. It can overestimate. An empty result space `{}` means the call cannot yield a value. It may finish without one or diverge.

Suppose `abort()` always diverges. Then `let s: string = if (ok) { "hello" } else { abort() };` can yield only `"hello"`. The diverging branch contributes `{}`, a subset of every set. Replacing `abort()` with `report(3)` allows normal completion without a value. If that path executes, Dynamic Chirp traps. Static Chirp rejects the assignment unless it can rule out that path.

## Closures/capturing

Lambdas (and constructed sets!) capture outer bindings **by value** at the moment the lambda or set expression is evaluated: 
  
```chirp
let make_adder(delta: int) => fn(x: int) => x + delta;
let multiple_of(n: int \ {0}) => { x: int | x % n == 0 };
  
let add_five = make_adder(5);
let fizz = multiple_of(3);
```

A lambda captures each outer binding used in its body, parameter constraints, or defaults. Reassigning that binding later leaves the captured value unchanged. Lambda sameness uses an opaque origin and the tuple of captured values as its components. For example, `make_adder(5) == make_adder(5)` is true, while `make_adder(5) == make_adder(6)` is false.

# Flow control

## Boolean expressions

A `bool_expr` is any expression whose *constraint* is a subset of `{true, false}`. 

## if/else

Each `if` or `else` branch takes a *control body* (`{ ... }` or a nested control-flow construct such as `if`, `match`, `while`, `for`, or `do`):

- `if (bool_expr) { ... } else { ... }` is a *statement* when either branch is a statement body.
- `if (bool_expr) { expr_a } else { expr_b }` is an *expression*, whose constraint is the union of the branches' constraints.
- `if (bool_expr) { ... }` without an `else` following it is always a *statement*.

## Loops

Loops are never expressions, always statements.

### For loops

Use `for (x in source)` for an enumerable collection, such as a sequence or string. The loop preserves duplicate elements. Use `for (x ∈ source)` when the source must be a set and each yielded element must still belong to it when bound.

`_is_enumerable(source)` checks whether the source supports traversal. `_is_finite(source)` checks whether that traversal is guaranteed to finish normally. A loop can traverse an uncertified source, including `int` and one-sided integer ranges. Use `break` to stop early.

An enumerated set with one orderable nature is traversed in ascending order. The `int` nature visits 0, 1, −1, 2, −2, and so on.

```chirp
for (x ∈ 0..100) {
    _print(x);
}

// reminder, the order of entries in enumerated sets does not mean anything. It's int's _Orderable trait that takes over.
for (x ∈ {3, 2, 1}) {
    _print(x); // Will print 123
}
```

`continue;` (skip to the next iteration) and `break;` (bail out of the loop) work like in C/C++. 

### While loops

`while (bool_expr) { ... }`

`continue;` and `break;` also work here.

## match

`match (expr) { set_expr => stmt, ... }`

- Every arm selector must evaluate to a set (to match a single value `v`, wrap it as `{v}` or `==v`).
- Matching must always be exhaustive against the set of values the match is being done against. 
- Use `_any => ...` as the last arm when you need a default.
- The first successful arm wins: the selector evaluates to a set, and the arm succeeds when the subject belongs to that set.
- If all branch statements are expressions, then the match itself is an expression. 
- The constraint of a match expression is the union of the constraints of all branches that cannot be proven unreachable.
- There is no special branch-composition syntax. Regular set composition operations are all you need. 

```chirp
let v = match(value) {
  {12} => "twelve",
  int \ {1, 2, 3} => "number but not 1, 2 or 3",
  {"abc"} => "b",
  _any => "error"
};
```

# Structs

A struct-definition is a nature with uniquely named slots and an optional `| predicate` whole-record invariant. Each slot has a fixed constraint and an optional default. Members must always satisfy their slot constraints and the struct's invariant, if present. Values of the same struct-definition compare member by member.

Natures use sameness by origin and components. For structs the components include the underlying shape (slot names, constraints, and optional invariant) and any slot defaults. Both origin and components must match.

```chirp
let vec3 = struct {
    x : int = 0,
    y : int = 0,
    z : int = 0,
};

let velocity = vec3(y=1);
let position : vec3 = vec3();

let other_vec3 = struct {
    x : int = 0,
    y : int = 0,
    z : int = 0,
};

// Both structs are identical but don't come from the same place, so they are different natures, which makes them inherently different.
vec3 == other_vec3; // false


// Repeated calls use the same struct origin. T determines the slot constraints.
let vec3_of(T: _nature) => struct { x: T, y: T, z: T };
vec3_of(int) == vec3_of(char); // false

let v1 = vec3_of(int)(x=0, y=1, z=2);
let v2 = vec3_of(int)(x=4, y=5, z=6); 

_nature_of(v1) == _nature_of(v2); // true! 
```

# Enums

An enum-definition is a nature whose signature is a finite, unordered set of uniquely named symbols. Each symbol names one distinct value of that nature. Two enum-definitions from different origins remain distinct even if their symbols match.

```chirp
let colors = enum {
    red, 
    green,
    blue,
};

match (some_color) {
    .red => "red",
    {colors.green} => "green",

    colors => "brown, probably"
};
```
# Teasers

Aka things I want to preempt questions for (or show off, to be fair) but don't want you to get bogged down in details with yet.

- `@some_set` yields the set of `_Dereferenceable` values that dereference (`*expr`) to values of `some_set`, unifying pointers/iterators/etc. under that trait, while `base[idx]` indexes `_Indexable` values.
- memory spans are ranges of memory addresses. e.g. Given two pointers `from` and `to`,  `from..=to` represents the memory region between them inclusively.

# Lexical rules

## Encoding

Chirp modules must be encoded in UTF-8.

## Comments

Comments begin with `//` and extend to the end of the line.

## Identifiers

- Identifiers consist of:
  - An optional leading underscore (`_`).
  - Exactly one Unicode `XID_Start` code point.
  - Zero or more Unicode `XID_Continue` code points.
- Identifiers beginning with an underscore are implementation-reserved and may only be defined by the interpreter or bootstrap.
- Identifier comparison is case-sensitive.

## ASCII fallbacks

- `_in` -> `∈`
- `_notin` -> `∉`
- `_union` -> `∪`
- `_inter` -> `∩`
- `<=` -> `≤`
- `>=` -> `≥`

Run `chirp fmt` to canonicalize transient `_`-prefixed ASCII spellings into their Unicode operators.

# Closing notes

AKA stuff that goes beyond the scope of what this document is meant to do, but that *some* readers will invariably be wondering.

## Paradoxical programs

While the way chirp separates type identity and constraints in two separate notions (natures and constraints) lets it avoid many problems that tend to creep up in classic type systems, it's not completely immune. In particular, since chirp supports predicate-based sets, it's not particularly hard to code paradoxes. 

For example, let's have a look at the classic Russell's paradox in chirp form, and see what happens:

```chirp
let r = {x : _Set | !(x ∈ x)};
let probe() => r ∈ r;
```

Evaluating the *constraint* of `r ∈ r` is simple. Chirp is under no obligation to return the actual value. It's only obligated to return a *conservative approximation* of which subset of `{true, false}` it can yield. `{true, false}` itself is a perfectly legitimate answer to that. One that the interpreter will reach via some resource exhaustion threshold. 

Defining `probe` captures `r`. Compiling `probe` can leave the membership test to runtime. If you write `_print(probe());` at module top level, staging tries to compute its value right there and diverges. Calling the compiled function has the same outcome. If a static array size depends on that value, compilation fails when the analyzer runs out of budget.

## Checked callback adapters


A caller can express the intended interface with an adapter that accepts `u8` and checks the wrapped callable's constraint for each actual argument.

```chirp
let byte = { n: int | 0 <= n && n <= 255 };
let increment(n: byte): int => n + 1;

let increment_byte(n: u8): int {
    _promise(n ∈ byte);
    increment(n=n)
}

let cb: fn((n: u8) -> int) = increment_byte;
cb(n=7); // 8
```

The declared constraints admit the adapter to the signature. Each invocation checks the promise before forwarding the argument. A false result raises a **panic**.

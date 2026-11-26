# Chirp: Core language

## Source text and tokens

Cover UTF-8, comments, Unicode identifiers, reserved names, literals, and ASCII spellings of operators.

## Scalar and string natures

The core language provides three additional built-in *natures*:

### Integers

- Its *values* are exactly the integers \(\mathbb{Z}\).
- Two integers are the *same* if and only if they are mathematically equal.

### Characters

- Its *values* are exactly the Unicode code points.
- Two *characters* are the *same* if and only if they are the same code point.

### Strings

- Its *values* are finite sequences of *characters*.
- Two *strings* are the *same* if and only if they have the same length and the *same* *character* at each position.

## Statements, expressions, and blocks

Cover operator precedence, statement terminators, and how the final expression of a `do` block supplies its value.

### Boolean and arithmetic operators

#### Logical operators

- Evaluating `!expr` evaluates `expr` in a value context; the yielded *value* MUST *belong* to the boolean *nature*, and `!expr` yields its logical negation (`false` for `true`, `true` for `false`).
- Evaluating `lhs && rhs`:
  1. Evaluate `lhs` in a value context; the yielded *value* MUST *belong* to the boolean *nature*.
  2. If `lhs` yields `false`, yield `false` immediately without evaluating `rhs`.
  3. If `lhs` yields `true`, evaluate `rhs` in a value context; the yielded *value* MUST *belong* to the boolean *nature*, and its *value* is the result of `lhs && rhs`.
- Evaluating `lhs || rhs`:
  1. Evaluate `lhs` in a value context; the yielded *value* MUST *belong* to the boolean *nature*.
  2. If `lhs` yields `true`, yield `true` immediately without evaluating `rhs`.
  3. If `lhs` yields `false`, evaluate `rhs` in a value context; the yielded *value* MUST *belong* to the boolean *nature*, and its *value* is the result of `lhs || rhs`.

#### Addition and subtraction

The *add trait* and *subtract trait* equip an implementing *nature* `Self` with binary `+` and `-` operations that support homogeneous or heterogeneous right-hand operands.

- An *implementation* of the *add trait* supplies:
  - `rhs_domain`, which MUST be a *set*.
  - `add`, which MUST be a *pure* *callable* that *belongs* to the *callable set* `(self: Self, rhs: rhs_domain) -> _any`.
- Symmetrically, an *implementation* of the *subtract trait* supplies `rhs_domain` (a *set*) and `sub` (a *pure* *callable* *belonging* to `(self: Self, rhs: rhs_domain) -> _any`).
- An *implementation* of the *add trait* or *subtract trait* has the **obligation** that `add` (respectively `sub`) respects *sameness* in both `self` and `rhs`.
- Evaluating `lhs + rhs` (and symmetrically `lhs - rhs`):
  1. Evaluate `lhs` (yielding `a`), then `rhs` (yielding `b`), each in a value context.
  2. Let `N` be `a`'s intrinsic *nature*. `N` MUST *implement* the *add trait* (respectively *subtract trait*).
  3. Let `impl` be `N`'s *implementation* of that *trait*.
  4. *Invoke* `impl.add` (respectively `impl.sub`) with `{self = a, rhs = b}` (which MUST *belong* to its *parameter space*), and yield its resulting *value*.

Integers *implement* both traits with `rhs_domain` equal to the integer *nature* and exact mathematical addition and subtraction.

> [!Note]
> Dispatching through the left operand's *nature* while allowing `add`'s *parameter space* to constrain `rhs` (and attach an optional *whole-record predicate*) supports both homogeneous arithmetic (`int + int -> int`) and heterogeneous stepping (`Iter + u64 -> Iter`).

## Declarations and scope

Cover `let`, constraint annotations, assignment, and how `mut`, `final`, and `pub` affect a binding.

## Structs, enums, and definition sites

Describe fixed slot constraints, whole-record predicate clauses, and defaults, record literals, member access, and enum symbols. Relate definition sites to origins in the data model.

(N.B. Draft rules relocated from the data model's Shapes section, to be cleaned up:)

- In a `shape` or `struct` declaration, each field or slot constraint expression is evaluated once, in declaration order, in the surrounding scope, and MUST yield a set. Field and slot identifiers introduce no bindings in that surrounding scope.
- A final `| predicate` clause attaches the whole-record predicate:
  - It is a predicate that captures free outer bindings by value when the shape or struct-definition is created.
  - Within it, each declared field or slot name binds the corresponding field or member of the candidate value, regardless of declaration order, shadowing outer names.
  - The whole-record predicate has a stable origin at the declaration site and uses ordinary computation sameness.

### Enums

An *enum-definition* is a *nature* with a finite, unordered set of uniquely named symbols (possibly empty).

- Each symbol denotes one distinct *value* of the *enum-definition*, and these are all its values.
- Two *values* of the *same* *enum-definition* are the *same* if and only if they correspond to the same symbol.
- *Enum-definitions* use Origin/Signature sameness. The *signature* is the set of its symbols.

```chirp
let colors = enum { red, green };
let signals = enum { red, green };

colors.green ∈ colors;     // true
signals.red == colors.red; // false
```

## Set expressions and operators

Cover enumerations, comprehensions, ranges, shapes, set algebra, belonging, and comparisons. Distinguish the meanings of braces in set, record, shape, and struct forms.

The operand of complement (`~`), both operands of union (`∪`), intersection (`∩`), difference (`\`), inclusion (`⊆`), and proper inclusion (`⊂`), the right operand of `∈` and `∉`, both arguments of `_coextensive`, the selector of a reached `:`-prefixed match arm, and a constraint annotation must each yield a set. A non-set value in any of those positions is an error.

### Belonging and non-belonging

- Evaluating `lhs ∈ rhs`:
  1. Evaluate `lhs` in a value context (yielding `v`), then evaluate `rhs` in a value context (yielding `S`).
  2. `S` MUST be a *set*.
  3. Evaluate whether `v` *belongs* to `S` and yield its Boolean result.
- Evaluating `lhs ∉ rhs`:
  1. Evaluate `lhs` in a value context (yielding `v`), then evaluate `rhs` in a value context (yielding `S`).
  2. `S` MUST be a *set*.
  3. Evaluate `v ∈ S`: if it yields `true`, yield `false`; if it yields `false`, yield `true`; if it diverges, **panics**, or triggers an **error**, `lhs ∉ rhs` fails in the same way.

### Predicate sets

A *predicate set* has a distinct built-in *nature* implementing the *set trait*. It is defined by a [*shape*](01_data_model.md#shapes) with one field and an *invariant*. The field's *constraint* is the set's *domain*. The *invariant* is the set's *predicate*.

- A *value* `v` *belongs* to the *predicate set* if and only if the one-field *record* assigning `v` to that field *belongs* to the *shape*.
- Testing whether `v` *belongs* to the *predicate set* tests that *record* against the *shape* and has the same outcome.
- Two *predicate sets* are the *same* if and only if their defining *shapes* are the *same*.

### Composed sets

A *composed set* has a distinct built-in *nature* implementing the *set trait*. It is a union (`A ∪ B`), an intersection (`A ∩ B`), or a complement (`~S`). Each operand MUST be a *set*. Difference (`A \ B`) is shorthand for `A ∩ (~B)`.

- A *value* *belongs* to a union exactly when it *belongs* to either operand, to an intersection exactly when it *belongs* to both operands, and to a complement exactly when it does not *belong* to its operand.
- A runtime belonging test for `x` against a *composed set* proceeds as follows.
  - For a union, evaluate `x ∈ A`. If it yields `true`, yield `true` immediately. If it yields `false`, evaluate `x ∈ B` and yield its result.
  - For an intersection, evaluate `x ∈ A`. If it yields `false`, yield `false` immediately. If it yields `true`, evaluate `x ∈ B` and yield its result.
  - For a complement, evaluate `x ∈ S` once and yield the negation of its result.
  - If an evaluated operand test diverges, **panics**, or triggers an **error**, the *composed set* test does likewise.
- Two *composed sets* are the *same* if and only if they have the same operation and their corresponding operands are the *same*, in order.

> [!Note]
> - `(A \ B) == (A ∩ (~B))` is true. Testing a value against either spelling skips `B` if the test against `A` yields `false`.
> - If `D` has a universal domain and a predicate body that always diverges, `D` is empty. Both `D ∪ _any` and `_any ∪ D` are universal. An explicit test against the first diverges, while a test against the second yields `true`. Thus union gives a sound upper bound for alternative result ranges even when testing that bound may diverge.

### Ordering and ranges

The *orderable trait* equips a *nature* with a total order (`≤`) over its *values*.

- Comparison takes two values of the implementing nature and MUST be a *predicate*. On every such pair its implementation has the **obligation** to complete normally with the Boolean answer for `≤`.
- An *implementation* of the *orderable trait* has the **obligation** that `≤` is a total order consistent with *sameness*:
  - Reflexive: `a ≤ a`, and if `a` and `b` are the *same*, then `a ≤ b` and `b ≤ a`.
  - Antisymmetric: if `a ≤ b` and `b ≤ a`, then `a` and `b` are the *same*.
  - Transitive: if `a ≤ b` and `b ≤ c`, then `a ≤ c`.
  - Total: for any *values* `a` and `b` of that *nature*, either `a ≤ b` or `b ≤ a`.
- Strict order (`a < b`) holds if and only if `a ≤ b` and `a` and `b` are not the *same*.

Integers implement this trait under the standard numerical order. Characters implement it under Unicode code point order.

Evaluating a binary ordering comparison `lhs <op> rhs` for `<op>` in `{<, ≤, >, ≥}` proceeds as follows:

1. Evaluate `lhs` (yielding `a`), then `rhs` (yielding `b`), each in a value context.
2. `a` and `b` MUST have the *same* intrinsic *nature* `N`, and `N` MUST *implement* the *orderable trait*.
3. Dispatch through `N`'s *orderable trait* *implementation* (`le`):
   - `a ≤ b` yields `le(left=a, right=b)`.
   - `a < b` yields `true` if `le(left=a, right=b)` yields `true` and `a` and `b` are not the *same*, and `false` otherwise.
   - `a ≥ b` yields `le(left=b, right=a)`.
   - `a > b` yields `true` if `le(left=b, right=a)` yields `true` and `a` and `b` are not the *same*, and `false` otherwise.

> [!Note]
> Because `a` and `b` MUST share the *same* *nature*, comparing *values* of different *natures* (such as `3 < 'a'`) is an **error**, matching range formation below.

Range expressions construct *sets* of a distinct built-in *nature* implementing the *set trait*. The expression `lower .. upper` constructs a half-open range and `lower ..= upper` a closed range.

- A *range set* has a lower bound, an upper bound, and a bound kind: *closed* (inclusive upper bound) or *half-open* (exclusive upper bound).
- Both bounds MUST have the *same* *nature*, and that *nature* MUST *implement* the *orderable trait*.
- The lower bound is always inclusive.
- A *value* *belongs* to a *range set* if and only if it has the bounds' *nature* and satisfies both bounds under that *nature*'s ordering:
  - For a *closed range*, it is at least the lower bound (`lower ≤ x`) and at most the upper bound (`x ≤ upper`).
  - For a *half-open range*, it is at least the lower bound (`lower ≤ x`) and strictly less than the upper bound (`x < upper`).
  - If the candidate has a different *nature*, belonging yields `false` without invoking the ordering.
- Two *range sets* are the *same* if and only if they have the same bound kind, their lower bounds are the *same*, and their upper bounds are the *same*.

> [!Note]
> - If the lower bound exceeds the upper bound, the range is empty.
> - Equal bounds give a singleton *closed range* or an empty *half-open range*.
> - Two empty ranges with different bounds (such as `5..3` and `9..1`) are *coextensive* but not the *same*, keeping *sameness* independent of the *orderable trait*.

## Lambdas, calls, and callable sets

Cover capture by value, fixed parameter constraints, whole-record invariants, defaults, named arguments, single-argument calls, and the distinction between lambda syntax (`=>`) and callable-set syntax (`->`).

(N.B. Draft rules relocated from the data model's Computations section, to be cleaned up:)

- A lambda’s *parameter space* is a *shape* with one field per parameter (and an optional `| predicate` whole-record predicate), paired with a *record* of *parameter defaults*. A parameterless lambda has the empty *shape* `shape {}` and no defaults.
- An omitted parameter constraint admits every value. Each parameter constraint expression is evaluated once in the surrounding scope when the parameter space is created and MUST yield a set. Parameter declarations introduce no bindings in that scope.
- A parameter list may end with `| predicate` under the same scope and capture rules as a shape invariant.
- A named call supplies arguments by name. Each parameter MUST receive at most one supplied argument, and each omitted parameter MUST have a default. A supplied argument takes precedence over its default.
- The completed arguments undergo the field and predicate checks for [record completion](02_exec_model.md#record-completion). On success the body receives the fields of the resulting argument record as its parameter bindings.
- A callable-set expression (`(...) -> expr`) specifies its input shape without defaults and evaluates `expr` once in the surrounding scope as its result constraint.

### Single-argument calls

A call expression `callee(arg)` MAY omit the parameter name when supplying a single argument.

- Evaluating `callee(arg)` evaluates `callee` and `arg`, requires `callee` to be a *callable*, and resolves its `param_space` and `param_defaults` (see [Callable](01_data_model.md#callable)).
- The target parameter identifier `k` is determined from `param_space` and `param_defaults` as follows:
  - If `param_space` declares exactly one field, `k` is that field's identifier (whether or not it is present in `param_defaults`).
  - Otherwise, if exactly one field declared by `param_space` is absent from `param_defaults`, `k` is that non-default field's identifier.
  - Otherwise (zero declared fields, or multiple declared fields with zero or more than one field absent from `param_defaults`), the single-argument call is an **error**.
- Once `k` is determined, the call proceeds identically to the named call `callee(k = arg)` under [Invocation](02_exec_model.md#invocation), completing any remaining defaulted fields from `param_defaults`, validating the completed record against `param_space`, and *invoking* `callee`.
- Static Chirp MUST establish that every *value* in `callee`'s *constraint* satisfies the target-parameter rule above and that the resulting call cannot encounter an **error**.

> [!Note]
> - Because target resolution uses the *callable trait* (`param_space` and `param_defaults`), single-argument calls work uniformly for lambdas, *natures* acting as constructors (such as `vec3({y=1})`, whose sole constructor parameter `fields` may or may not have a default), and user-defined `_Callable` *values*.
> - Allowing at most one unnamed argument preserves the unordered nature of *shapes*: parameter declaration order never affects call resolution.
> - A *callable set* such as `(x: int) -> int` admits *callables* with multiple defaulted parameters (for example `(x: int = 0, y: int = 0) => x + y`), for which a single-argument call has no unique target and is an **error**. Consequently, calling an abstract *binding* constrained only to `(x: int) -> int` requires a named call (`f(x=v)`) in Static Chirp, whereas direct calls to known *callables* can omit the name.

```chirp
let square = (x: int) => x * x;
let greet  = (name: string = "world") => name;
let inc    = (x: int, step: int = 1) => x + step;
let sum2   = (a: int = 0, b: int = 0) => a + b;
let vec3   = struct { x: int = 0, y: int = 0, z: int = 0 };

square(5);        // 25: single parameter `x`
greet("Chirp");   // "Chirp": single parameter `name` (even though defaulted)
inc(5);           // 6: single non-default parameter `x` (`step` defaults to 1)
vec3({y=1});      // single constructor parameter `fields`
sum2(5);          // error: two parameters, zero non-default parameters
```

## Conditional evaluation and iteration

Evaluate the `match` subject once. Visit arms in source order and evaluate each reached selector once.

- A value arm (`v => body`) succeeds when the subject and `v` are the same under Chirp’s sameness rules. This applies even when `v` is itself a set.
- A set arm (`: S => body`) requires `S` to yield a set and succeeds when the subject belongs to that set.

Evaluate the body of the first successful arm and end the search. The arms must be exhaustive over the subject's constraint.

Cover `if` expressions and statements, `for` and `while` loops, and the targets of `break` and `continue`.

## Modules and the initial environment

Describe module-level evaluation, public bindings, and the interpreter-provided `_import`. Identify the syntax and operations available before protocol registration.

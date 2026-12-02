# Chirp: Core language

## Source text and tokens

Lexical rules are defined normatively in [Appendix A](appendix_a_lexical.md). In summary:

- A Chirp module MUST be valid UTF-8. Line comments begin with `//` and extend to the next line ending or end of file.
- Identifiers consist of an optional leading `_`, one Unicode `XID_Start` code point, and zero or more `XID_Continue` code points (Unicode 18.0), compared case-sensitively without normalization. Ordinary modules MAY reference `_`-prefixed identifiers and MUST NOT define them.
- Control labels have the form `#name`, where `name` follows identifier rules; `#_`-prefixed labels are reserved and MUST NOT be written in ordinary modules.
- Literals comprise arbitrary-precision decimal integers, single-scalar character literals (`'a'`), and UTF-8 string literals (`"..."`), with `\n`, `\r`, `\t`, `\\`, `\'`, `\"`, `\0`, and `\u{H...}` escapes.
- The lexer maps the transient ASCII operator spellings `_in` (`∈`), `_notin` (`∉`), `_union` (`∪`), `_inter` (`∩`), `<=` (`≤`), and `>=` (`≥`) to their corresponding operator tokens before parsing.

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

Expression grammar and operator precedence are specified in [Appendix B](appendix_b_grammar.bnf). From tightest to loosest binding, operators group as: postfix (`.f`, `[i]`, `(...)`), prefix (`~`, `!`, `-`, `@`, `*`, and prefix comparisons `==`, `!=`, `<`, `≤`, `>`, `≥`), multiplicative (`*`, `/`, `%`), additive (`+`, `-`), two-bound ranges (`..`, `..=`), intersection (`∩`), union and difference (`∪`, `\`), pipe (`|>`), binary comparisons (`==`, `!=`, `∈`, `∉`, `<`, `≤`, `>`, `≥`), logical conjunction (`&&`), logical disjunction (`||`), and unparenthesized arrow lambdas and jump expressions (`return`, `break`, `continue`).

- A *control body* is either a direct block `{ ... }` (with the same block and tail-expression rules as `do { ... }`) or a nested control-flow construct (`if`, `while`, `for`, `match`, or `do`). Every *control body* ends at a closing `}`. Standalone blocks in statement or expression position still require `do { ... }`; bare `{ ... }` is a braced *set* or *record* literal in expression position and never a standalone statement block in a statement list.
- A standalone `do` block MAY carry a control label `#label` and/or a result *constraint* `: C` (`do [#label] [: C] { ... }`), where `C` is parsed as `<disjunction>`:
  - When `: C` is present, `C` is evaluated once in the surrounding scope before entering the block and MUST yield a *set*. Every normal completion of the block (via a tail expression or a `break #label expr` targeting this block) MUST supply a *value* *belonging* to `C`; falling through without a *value* is an **error**. Exiting the block via `return` or a `break`/`continue` targeting an outer construct bypasses `: C`.
  - A `do` block is a value-form expression if it has a tail expression, has an explicit `: C` constraint, or carries a `#label` targeted by a value-carrying `break #label expr` within its body; otherwise it is a statement block.
- An *arrow body* has the form `=> statement`, introducing a single statement (which may be an expression) and extending as far right as its enclosing delimiter allows.
- The enclosing construct determines whether a body is evaluated in a value or statement context, propagating that context to its branches, arms, or trailing expression. In a statement context, a block's trailing expression is evaluated in a statement context (so a trailing call MAY complete without a *value*, and any yielded *value* is discarded).
- In a statement list, a statement `do { ... }` block (with no trailing expression, no `: C`, and no targeted value-break), a statement `match { ... }` (with at least one action arm), any `while` or `for` loop, an `if` without `else`, an `if ... else ...` whose branches are both unambiguous statement bodies, an `impl ...` statement, or a `let` named function with a *control body* is a brace-ended statement and MAY omit its trailing semicolon. A syntactically value-form `do { ... }`, `match { ... }`, or `if ... else ...`—as well as an `if ... else ...` with at least one non-statement branch, any `let` value binding, or any arrow-bodied named function—MUST be followed by `;` as a non-tail entry.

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

#### Addition, subtraction, multiplication, division, and remainder

The *add trait*, *subtract trait*, *multiply trait*, *divide trait*, and *remainder trait* equip an implementing *nature* `Self` with binary `+`, `-`, `*`, `/`, and `%` operations that support homogeneous or heterogeneous right-hand operands.

- An *implementation* of the *add trait* (`_Add`), *subtract trait* (`_Sub`), *multiply trait* (`_Mul`), *divide trait* (`_Div`), or *remainder trait* (`_Rem`) supplies:
  - `rhs_domain`, which MUST be a *set*.
  - `add` (respectively `sub`, `mul`, `div`, `rem`), which MUST be a *pure* *callable* that *belongs* to the *signature* `(pos self: Self, pos rhs: rhs_domain) -> _any`.
- Each *implementation* has the **obligation** that its operation (`add`, `sub`, `mul`, `div`, or `rem`) respects *sameness* in both `self` and `rhs`.
- Evaluating `lhs + rhs` (and symmetrically `lhs - rhs`, `lhs * rhs`, `lhs / rhs`, `lhs % rhs`):
  1. Evaluate `lhs` (yielding `a`), then `rhs` (yielding `b`), each in a value context.
  2. Let `N` be `a`'s intrinsic *nature*. `N` MUST *implement* the corresponding *trait*.
  3. Let `impl` be `N`'s *implementation* of that *trait*.
  4. *Invoke* `impl.add` (respectively `impl.sub`, `impl.mul`, `impl.div`, `impl.rem`) with `{self = a, rhs = b}` (which MUST *belong* to its *parameter space*), and yield its resulting *value*.
- Compound assignments `target += rhs`, `target -= rhs`, `target *= rhs`, `target /= rhs`, and `target %= rhs` dispatch the corresponding binary operation through the same *trait* protocol and reassign `target` under ordinary assignment *constraint* checking.

#### Unary negation

The *negate trait* (`_Neg`) equips an implementing *nature* `Self` with unary `-`.

- An *implementation* of the *negate trait* supplies:
  - `neg`, which MUST be a *pure* *callable* that *belongs* to the *signature* `(pos self: Self) -> _any`.
- An *implementation* of `_Neg` has the **obligation** that `neg` respects *sameness* in `self`.
- Evaluating `-expr`:
  1. Evaluate `expr` in a value context, yielding `a`.
  2. Let `N` be `a`'s intrinsic *nature*. `N` MUST *implement* the *negate trait*.
  3. Let `impl` be `N`'s *implementation* of the *negate trait*.
  4. *Invoke* `impl.neg` with `{self = a}` (which MUST *belong* to its *parameter space*), and yield its resulting *value*.

Unary `-` binds tighter than `*`, `/`, and `%` (for example, `-x * y` groups as `(-x) * y`, `--x` groups as `-(-x)`, and prefix comparison *sets* such as `>=-1` and `< -x` group as `>= (-1)` and `< (-x)`).

#### Integer arithmetic

Integers *implement* all six arithmetic *traits*:

- `_Add`, `_Sub`, and `_Mul` with `rhs_domain` equal to the integer *nature* and exact mathematical addition, subtraction, and multiplication.
- `_Div` and `_Rem` with `rhs_domain` equal to `int \ {0}` and exact integer division and remainder **truncating toward zero**: for any `a ∈ int` and `b ∈ int \ {0}`, `a == (a / b) * b + (a % b)`, `0 ≤ |a % b| < |b|`, and `a % b` is `0` or has the same sign as `a`. Dividing or taking remainder by `0` fails argument admission against `rhs_domain` and is therefore an **error** (requiring Static Chirp to establish `0 ∉ rhs`).
- `_Neg` with exact mathematical negation (`-0 == 0`).

> [!Note]
> Dispatching through the left operand's *nature* while allowing the method's *parameter space* to constrain `rhs` (and attach an optional *whole-record predicate*) supports homogeneous arithmetic (`int + int -> int`), domain-restricted arithmetic (`int / (int \ {0}) -> int`), and heterogeneous operations (`Iter + u64 -> Iter`, `Vec2 * int -> Vec2`).

### Unary dereference and indexing

- Prefix `*expr` evaluates dereference according to [Evaluating dereference and indexing](02_exec_model.md#evaluating-dereference-and-indexing).
- Postfix `base[idx]` evaluates indexing according to [Evaluating dereference and indexing](02_exec_model.md#evaluating-dereference-and-indexing).

## Declarations and scope

A module starts with the public bootstrap bindings in scope. The module top level and each nested block introduce lexical scopes. Evaluate declarations in source order. Resolve names in an ordinary initializer and its constraint before introducing the new binding. Redeclaring a non-final name in the same block introduces a fresh binding from that point onward, including when it shadows a parameter. Existing closures retain their original captures. The [recursive group rules](#recursive-groups) govern formation of recursive groups. A binding goes out of scope at the end of its block. Captured values survive it.

An immutable binding MUST NOT be reassigned. A visible final binding forbids introduction of the same name, including by a parameter, loop variable, or destructuring target. Public bootstrap final bindings have this protection in every module. A final export from an ordinary module conveys its value to importers with no restriction on their local names.

Only module-level declarations MAY use `pub`. Public bindings MUST be immutable.

- Every `let` that introduces a *mutable binding* MUST explicitly declare its *constraint* with `: C`. The same requirement applies to each `mut` item in a destructuring declaration, including renamed items. Omitting `: C` on a mutable binding is a syntax **error**, diagnosed before evaluation. Immutable bindings MAY omit `: C`.

### Record, struct, and enum destructuring

A destructuring declaration `let <destructure-modifiers> { item_1, ..., item_n } = expr;` binds named fields, members, or enum symbols into local *bindings*:

- Each item has either shorthand form `name [: C]` or `mut name : C` (`src = name`, `local = name`), or renamed form `src = local [: C]` or `src = mut local : C`.
- All `local` identifiers MUST be pairwise distinct within the declaration.
- Evaluate each present *constraint* expression `C` once in source order in the surrounding scope; each MUST yield a *set*.
- Evaluate `expr` in a value context, yielding `v`. `v` MUST be either a *record* or *struct-value* possessing every `src_i`, or an *enum-definition* declaring every symbol `src_i`. Unmentioned fields, members, or symbols are ignored.
- The declaration-wide modifiers are empty, `final`, `pub`, or `pub final`. Both forms containing `pub` MUST use exclusively immutable items, including renamed items.
- Check every target and its initial value against the ordinary `let` *binding* rules before introducing any binding. Apply the declaration-wide modifiers to each binding and per-item `mut` to that item.

### Callable entries in record literals

Within a record literal, `name(params) [: R] body` denotes the field initializer `name = fn(params) [: R] body` with ordinary lambda capture and evaluation in field order. A function body following the parameter list and optional result constraint identifies a callable entry. A call expression in an enumerated set, such as `{ f() }`, evaluates the call. Both a single callable entry and a trailing comma are permitted.

### Functional record update

A braced record update `{ ...base, k1 = e1, ..., kn = en }` (or `{ ...base }`) evaluates `base` in a value context—which MUST yield a *record* or *struct-value* `b` (`b ∈ has {}`)—then evaluates `e1`, ..., `en` in source order with pairwise distinct keys `k1`, ..., `kn`, and yields a *record* containing every field or member of `b` with each `ki = vi` replacing `b`'s entry for `ki` if present or adding it if absent.

## Structs, enums, and definition sites

- A *record* literal `{ k1 = e1, ..., kn = en }` (which MAY include [callable entries](#callable-entries-in-record-literals)) evaluates its entry expressions in source order in value contexts; its keys MUST be pairwise distinct. An empty *record* is obtained from `_empty_record` (bare `{}` is the empty *enumerated set*).
- Postfix member access `expr.field` evaluates `expr` in a value context:
  - If `expr` yields a *record* or *struct-value*, `field` MUST name one of its fields or members, and `expr.field` yields that *value*.
  - If `expr` yields an *enum-definition*, `field` MUST name one of its declared symbols, and `expr.field` yields the corresponding *enum-value*.
  - If `expr` yields a *trait*, `expr.field` yields the [*trait dispatcher*](#value-dispatched-trait-invocation) for that *trait* and `field`.
  - Any other receiver or missing field/symbol is an **error**.
- In a `has` or `struct` declaration, each field or slot *constraint* expression is evaluated once, in declaration order, in the surrounding scope, and MUST yield a *set*. Field and slot identifiers MUST be pairwise distinct and introduce no bindings in that surrounding scope. In a `struct` declaration, each present default expression is evaluated once in declaration order in the surrounding scope after all slot *constraints* have been evaluated, and MUST yield a *value* *belonging* to its slot's *constraint*.
- A final `| predicate` clause attaches the *whole-record predicate*:
  - It is a *predicate* that captures free outer *bindings* by value when the *shape* or *struct-definition* is created.
  - Within it, each declared field or slot name binds the corresponding field or member of the candidate *value*, regardless of declaration order, shadowing outer names.
  - The *whole-record predicate* has a stable *origin* at the declaration site and uses ordinary *computation* *sameness*.
- `has { ... }`, `struct { ... }`, `enum { ... }`, `trait(Self) { ... }`, `(...) -> R`, and `fn(P)` lower directly to their intrinsic factory operations ([Definition factories and origins](02_exec_model.md#definition-factories-and-origins)) without performing any binding lookup. Each syntactic `struct`, `enum`, and `trait` expression supplies its unique, stable definition-site token `O_site ∈ _origin` as `origin`.
- Within a positional sequence shape `has [ ... ]`, a position MAY use the shorthand `{ field: C, ... }` (one or more `IDENT : <expression>` entries, with an optional trailing comma, occupying the entire position) as syntactic sugar for `has { field: C, ... }`. Inside `has [ ... ]`, `{}` remains the empty *enumerated set*, `{ e }` remains a singleton *enumerated set*, and `{ x: C | p }` (top-level `|` after the first constraint) remains a *predicate set*; use an explicit `has { ... }` for a *whole-record predicate*, an empty record *shape*, or a record *shape* used as an operand of a larger expression.

### Enums

An *enum-definition* is a *nature* with a finite, unordered set of uniquely named symbols (possibly empty).

- Each symbol denotes one distinct *value* of the *enum-definition*, and these are all its values.
- Two *values* of the *same* *enum-definition* are the *same* if and only if they correspond to the same symbol.
- *Enum-definitions* use [sameness by origin and components](01_data_model.md#sameness-by-origin-and-components). The compared component is the set of its symbols.

```chirp
let colors = enum { red, green };
let signals = enum { red, green };

colors.green ∈ colors;     // true
signals.red == colors.red; // false
```

## Set expressions and operators

Braced forms in expression position are distinguished syntactically:

- `{}` is the empty *enumerated set*, and `{ e1, ..., en }` evaluates `e1`, ..., `en` in source order in value contexts and yields the *enumerated set* of those *values*.
- `{ x [: D] | p }` constructs a [*predicate set*](#predicate-sets).
- `{ k1 = e1, ... }` (including callable entries) and `{ ...base, ... }` construct *records*.
- Keyword-prefixed forms `has { ... }`, `struct { ... }`, `enum { ... }`, `trait(Self) { ... }`, `mutual { ... }`, and `do { ... }` construct *shapes*, *struct-definitions*, *enum-definitions*, *traits*, *recursive groups*, and standalone blocks respectively.

The operand of complement (`~`), the operand of prefix dereference-set (`@`), both operands of union (`∪`), intersection (`∩`), and difference (`\`), the right operand of `∈` and `∉`, the selector of a reached `match` arm, and a constraint annotation MUST each yield a *set*. A non-*set* *value* in any of those positions is an **error**. Public set-comparison operators (`⊆`, `⊂`, and `_coextensive`) are omitted in v0.1.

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

### Label sets

A *label set* `.L` (written `.` followed by an identifier `L` without a binding lookup) has a distinct built-in *nature* implementing the *set trait*.

- A *value* *belongs* to `.L` if and only if it is an *enum-value* with symbol `L`. The test examines immutable structure and always completes with a Boolean; its outcome (and that of `~.L`) is stable across *permitted extensions* of the *trait registry*.
- Two *label sets* are the *same* if and only if their identifiers are the same under the lexical identifier rules.
- For an *enum-definition* `E` declaring `L`, exactly one *value* of `E` *belongs* to `.L`.
- For `.L`, `_natures_in_set(.L)` yields `_nature`, `_is_finite(.L)` and `_is_enumerable(.L)` yield `false`, and `belongs_range(self=.L, candidates=C)` yields:
  - for an *enumerated set* `C` (within budget), the set of Boolean answers across its entries (`{false}` when empty);
  - for an *enum-definition* `E`, `{false}` if `E` lacks symbol `L`, `{true}` if its sole symbol is `L`, and `{true, false}` otherwise;
  - `{false}` for any other *nature* `N` (or when every possible candidate *nature* in `C` is known not to be an *enum-definition* declaring `L`);
  - `{true, false}` (or a tighter sound answer) otherwise.

### Dereference sets

- The prefix operator `@` takes an operand expression, which MUST yield a *set* `S`, and yields the *dereference set* `@S` (see [Dereference sets](01_data_model.md#dereference-sets)).
- Passing a non-*set* *value* to `@` (such as `@'/'` instead of `@{'/'}`) is an **error**.

> [!Note]
> Requiring a *set* operand preserves Chirp's rule that values are never implicitly coerced into singleton *sets*. Without this rule, `@small` (where `small = {1, 2}`) would be ambiguous between "points to `1` or `2`" and "points to the set `{1, 2}`". In a set-based match, `small => ...` selects either integer and `{small} => ...` selects the set itself.

### Ordering and ranges

The *orderable trait* equips a *nature* with a total order (`≤`) over its *values*.

- Comparison takes two values of the implementing nature and MUST be a *predicate*. On every such pair its implementation has the **obligation** to complete normally with the Boolean answer for `≤`.
- An *implementation* of the *orderable trait* has the **obligation** that `≤` is a total order consistent with *sameness*:
  - Reflexive: `a ≤ a`, and if `a` and `b` are the *same*, then `a ≤ b` and `b ≤ a`.
  - Antisymmetric: if `a ≤ b` and `b ≤ a`, then `a` and `b` are the *same*.
  - Transitive: if `a ≤ b` and `b ≤ c`, then `a ≤ c`.
  - Total: for any *values* `a` and `b` of that *nature*, either `a ≤ b` or `b ≤ a`.
- Strict order (`a < b`) holds if and only if `a ≤ b` and `a` and `b` are not the *same*.

Integers implement this trait under the standard numerical order. Characters implement it under Unicode code point order. Strings implement it under total lexicographical order over Unicode code points.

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

Range expressions construct *sets* of a distinct built-in *nature* implementing the *set trait*. Binary `lower .. upper` constructs a two-bound half-open range and `lower ..= upper` a two-bound closed range. Prefix `<upper`, `≤upper` (or `<=upper`), `>lower`, and `≥lower` (or `>=lower`) construct one-bound ranges (see [Comparison sets](#comparison-sets)).

- A *range set* has an optional lower bound (inclusive or exclusive when present), an optional upper bound (inclusive or exclusive when present), and at least one bound present:
  - In `lower .. upper`, the lower bound is inclusive and the upper bound is exclusive.
  - In `lower ..= upper`, both bounds are inclusive.
  - In `<upper` and `≤upper`, only the upper bound is present (exclusive and inclusive respectively).
  - In `>lower` and `≥lower`, only the lower bound is present (exclusive and inclusive respectively).
- For a two-bound range, both bounds MUST have the *same* *nature*, and that *nature* MUST *implement* the *orderable trait*. For a one-bound range, the bound's *nature* MUST *implement* the *orderable trait*.
- A *value* `x` *belongs* to a *range set* if and only if it has the bound(s)' *nature* and satisfies each present bound under that *nature*'s ordering:
  - An inclusive lower bound requires `lower ≤ x`; an exclusive lower bound requires `x > lower` (equivalently `lower < x`).
  - An inclusive upper bound requires `x ≤ upper`; an exclusive upper bound requires `x < upper`.
  - If the candidate has a different *nature*, belonging yields `false` immediately without invoking the ordering.
- Two *range sets* are the *same* if and only if they have bounds in the same positions, the same inclusivity at each present bound, and *same* bound *values* at each present bound.
- For a *range set* `R`, its *nature* alone bounds the possible candidate *natures* that can *belong* to `R`. Consequently, `belongs_range` on `R` yields `{false}` whenever all candidates have *natures* other than `R`'s bound *nature*; an implementation MAY use known endpoints to bound the Boolean answers for candidates of that *nature*, with `{true, false}` always available as a conservative answer.

> [!Note]
> - If a two-bound range's lower bound exceeds its upper bound, the range is empty. Equal bounds give a singleton closed range or an empty half-open range.
> - `(<=3) == (≤3)` is `true`. The integer ranges `<3` and `<=2` are *coextensive* and have different bounds, so `(<3) == (<=2)` is `false`. Likewise, two empty ranges with different bounds (such as `5..3` and `9..1`) are *coextensive* and not the *same*, keeping *sameness* independent of the *orderable trait*.
> - A one-sided range has no implicit endpoint. Enumerating a range requires a supported enumeration for its *values*; an ordering alone supplies neither a starting *value* nor a way to visit successive *values*.

### Comparison sets

A prefix comparison constructs the *set* of candidates satisfying the written comparison against a single bound.

- Postfix member access, indexing, and calls bind more tightly than prefix operators; prefix operators group from the right and bind more tightly than binary operators. Thus `==colors.red` takes the bound `colors.red`, `>=-1` takes the bound `-1`, and a computed sum is written `<(a + b)`.
- Evaluating `<op> expr` for `<op>` in `{==, !=, <, ≤, >, ≥}` evaluates `expr` once in a value context. If it completes normally yielding a *value* `b`, it constructs the *set* below (and testing the resulting *set* uses the saved bound `b`):

| Expression | Constructed *set* | Candidates that *belong* |
| --- | --- | --- |
| `==b` | The *enumerated set* `{b}` | Every *value* the *same* as `b` |
| `!=b` | The *composed set* `~{b}` | Every *value* other than `b` under *sameness* |
| `<b` | Exclusive-upper one-bound *range set* | *Values* of `b`'s *nature* strictly below `b` (`x < b`) |
| `<=b` or `≤b` | Inclusive-upper one-bound *range set* | *Values* of `b`'s *nature* at or below `b` (`x ≤ b`) |
| `>b` | Exclusive-lower one-bound *range set* | *Values* of `b`'s *nature* strictly above `b` (`x > b`) |
| `>=b` or `≥b` | Inclusive-lower one-bound *range set* | *Values* of `b`'s *nature* at or above `b` (`x ≥ b`) |

- `==b` and `!=b` accept any *value* `b`, including a *set*, and use the ordinary *enumerated set* and *complement* rules (including `belongs_range` and registry stability).
- `<b`, `≤b`, `>b`, and `≥b` require `b`'s *nature* to *implement* the *orderable trait* at construction (see [Ordering and ranges](#ordering-and-ranges)).

> [!Note]
> `"hello" ∈ !=3` and `"hello" ∈ ~(<3)` are `true`. Both `"hello" ∈ <3` and `"hello" ∈ >=3` are `false`. Within `int`, the complement of `<3` (`int \ (<3)`) is *coextensive* with `>=3`.

```chirp
let safe_div(num: int, den: int ∩ !=0) => num / den;
let adult_age = >=18;
let between(lo: int, hi: int) => (>=lo) ∩ (<hi);
```

## Lambdas, calls, and signatures

- A lambda literal (`fn(...)`) or named function declaration (`let [pub] [final] name(...)`) captures every free outer *binding* it references by value at creation time ([Computations](01_data_model.md#computations)) and accepts an optional inline result *constraint* `: R` after its parameter list, followed by either a *control body* or an *arrow body*.
- A declaration `let [pub] [final] name(params) [: R] body` expands to `let [pub] [final] name = fn(params) [: R] body` at the declaration site, except that a named function declaration with a *control body* MAY omit its trailing semicolon in a statement list, whereas an arrow-bodied named function (or ordinary `let` binding) MUST end with `;`.
- When `: R` is present, `R` is parsed as `<disjunction>` (excluding unparenthesized arrow-bodied lambdas anywhere inside it), so `: R` parses unambiguously before `=>` and before any *control body*.
- Because a control-bodied lambda ends at its closing `}` while an arrow-bodied lambda extends as far right as its enclosing delimiter allows, following postfix and binary operators bind outside a control-bodied lambda (e.g. `fn(x) { x }(5)`) and inside an arrow-bodied lambda (e.g. `fn(x) => x(5)`). Parenthesize an arrow-bodied lambda to apply an outer operator (e.g. `(fn(x) => x)(5)`).
- For a lambda or named function body, the invocation's call-site context determines whether a *value* is required: when invoked in a value context, the body is evaluated in a value context; when invoked in a statement context, the body is evaluated in a statement context.
- A lambda’s *parameter space* is a *shape* with one field per parameter (and an optional `| predicate` whole-record predicate), paired with a *record* of *parameter defaults*. A parameterless lambda `fn() => body` or `fn() {}` has the empty *shape* `has {}` and no defaults.
- An omitted parameter *constraint* in a lambda or *signature* expression, or an omitted domain in a *predicate set*, denotes *the any set* without name lookup. Each parameter constraint expression is evaluated once in the surrounding scope when the parameter space is created and MUST yield a set. Parameter declarations introduce no bindings in that scope.
- A parameter list may end with `| predicate` under the same scope and capture rules as a shape invariant.
- A named call supplies arguments by name. Each parameter MUST receive at most one supplied argument, and each omitted parameter MUST have a default. A supplied argument takes precedence over its default.
- The completed arguments undergo the field and predicate checks for [record completion](02_exec_model.md#record-completion). On success the body receives the fields of the resulting argument record as its parameter bindings.
- A *parameter space* expression `( ... )` (or `()` for the empty *parameter space*) evaluates to a *value* of *nature* `_param_space`:
  1. Parenthesized forms in `<primary>` are disambiguated syntactically: `()`, `(pos IDENT ...)`, `(IDENT : ...)`, `(IDENT , ...)`, and `(IDENT | ...)` parse as `<param-space>`. `(x)` and `(pos)` remain parenthesized expressions, and single-item `(x = d)` is a syntax **error** (write `(x: _any = d)` or `(pos x = d)`).
  2. Evaluate parameter *constraints* once in declaration order in the surrounding scope (each MUST yield a *set*; omitted constraints denote `_any`). Parameter identifiers MUST be pairwise distinct. Then evaluate any default expressions once in declaration order in the surrounding scope; each default MUST *belong* to its parameter's *constraint* under strict registry stability.
  3. Form the optional *whole-record predicate* (`| p`) under the usual *shape* capture and definition-site rules, with parameter names in scope within `p`. A predicate requires at least one parameter.
- The right-associative binary `->` operator (`<sig-arrow>`, looser than `∪`/`\`/`∩` and tighter than `|>` and comparisons) constructs a value-producing *signature* (`lhs -> rhs`):
  1. `lhs` MUST evaluate to a `_param_space` whose `defaults` is `_empty_record`. Passing a non-`_param_space` or a `_param_space` containing defaults is an **error**.
  2. When `lhs` is a syntactic `<param-space>` literal (not wrapped in outer grouping parentheses), its parameter names are in lexical scope in `rhs`, and any free reference to them forms a dependent result declaration using the [same lexical rules as `: R`](02_exec_model.md#forming-and-invoking-a-result-constrained-lambda). When `lhs` is any other expression (such as a binding `P` or a parenthesized `((T: _nature))`), `rhs` is evaluated in the surrounding scope (and MUST yield a *set*) to form a fixed result declaration.
  3. Construct the *signature* directly without looking up a constructor binding.
- A procedure signature expression `fn(P)` evaluates `P` in the surrounding scope; `P` MUST yield a `_param_space` whose `defaults` is `_empty_record`, and constructs the corresponding procedure *signature* (with no result declaration).

### Dependent result syntax

A free parameter reference in `: R` or `-> R` makes the declaration dependent. A parameter can select the result set even when an outer binding has the same name.

```chirp
let keep(T: _nature, x | x ∈ T): T => x;
keep(T=int, x=2);       // 2
keep(T=int, x="two");   // error during argument admission

let bad(x: int): x => x;
bad(x=2);               // error during the result check
```

### Explicit positional arguments and pipes

Parameters in lambdas, named functions, and signatures, as well as slots in `struct` definitions, MAY be prefixed with the contextual modifier `pos` to opt into positional calling (for example, `fn(pos a: int, pos b: int) => a + b` or `struct { pos value: int }`). The marked names in source order form the callable's *positional order* (`[]` when none are marked). `pos` remains a valid ordinary identifier everywhere else, including as a parameter or slot name (`fn(pos: int) => pos`).

A call expression MAY supply zero or more unnamed positional arguments followed by zero or more named arguments:

- `callee(arg0, ..., arg_{m-1})`
- `callee(arg0, ..., arg_{m-1}, k1 = v1, ..., kn = vn)`

A call expression MUST NOT combine positional arguments with a record spread (`...base`), and MUST NOT place an unnamed argument after a named argument.

Evaluation proceeds as follows:

1. Evaluate `callee`, then `arg0`, ..., `arg_{m-1}`, then `v1`, ..., `vn` in source order (each in a value context).
2. `callee` MUST be a *callable* or a [*trait dispatcher*](#value-dispatched-trait-invocation). For an ordinary *callable*, resolve its `param_space` and `param_defaults` (see [Callable](01_data_model.md#callable)). A *trait dispatcher* selects a *callable* after argument evaluation and uses the receiver placement rule below.
3. The named keys `K = {k1, ..., kn}` MUST be pairwise distinct, and every key in `K` MUST name a declared field of `param_space`. Reserve those fields for their supplied values.
4. If `m > 0`, resolve `callee`'s `param_order` under strict registry stability. Filter `param_order` by skipping any label in `K`. If `m` exceeds the number of remaining positional labels, the call is an **error**. Otherwise, bind `arg0`, ..., `arg_{m-1}` to the first `m` remaining positional labels in order.
5. Complete the resulting argument record from `param_defaults`, validate against `param_space`, and *invoke* `callee` under [Invocation](02_exec_model.md#invocation).

Static Chirp MUST establish a valid field mapping and satisfy argument completion and invocation checks for every *value* in `callee`'s *constraint*.

#### Pipe operator

The binary pipe operator `lhs |> rhs` prepends a *value* as the first positional argument of a *callable* or *trait dispatcher* on the right-hand side.

- `|>` is **left-associative** and binds tighter than comparison operators (`==`, `!=`, `∈`, `∉`, `<`, `≤`, `>`, `≥`) and looser than set-algebra operators (`∪`, `\`, `∩`), ranges, and arithmetic.
- The right-hand operand `rhs` (a `<union>` expression) is classified by its top-level syntactic form:
  1. **Call form** `callee(args)` (a top-level postfix call expression):
     - `args` MUST NOT use a record spread (`x |> f(...r)` is an **error**). Any positional and named arguments in `args` are allowed.
     - Evaluates `lhs` first (yielding `arg0`), then `callee`, then any right-hand positional and named argument expressions in source order (each in a value context), prepending `arg0` before the right-hand positional arguments.
  2. **Bare callable form** `callee` (any `<union>` expression whose top-level form is not a call expression, including an identifier, a member projection such as `str.len` or `f().g`, an index expression, or a parenthesized expression such as `(make_adder(5))`):
     - Evaluates `lhs` first (yielding `arg0`), then `callee` (each in a value context), and performs the positional call `callee(arg0)`.

> [!Note]
> - Skipping reserved named fields in positional order (`add(1, a=0)` and `1 |> add(a=0)` both map to `{a=0, b=1}`) lets callers pipe into any positional parameter by naming earlier ones.
> - `lhs |> add(2)` has the same field mapping as `add(lhs, 2)`.
> - `lhs |> f()` and `lhs |> f` behave identically when `f` is a *callable*. To pipe into a *callable* returned by a call, parenthesize the call: `5 |> (make_adder(3))`.

```chirp
let add(pos a: int, pos b: int): int => a + b;
let inc(pos x: int, step: int = 1): int => x + step;
let square(pos x: int): int => x * x;
let Box = struct { pos value: int };

add(1, 2);                     // 3: a=1, b=2
add(1, a=0);                   // 1: a=0, b=1
add(b=2, a=1);                 // 3: a=1, b=2
1 |> add(2);                   // 3: a=1, b=2
5 |> inc |> square;            // 36: left-associative pipe chaining
5 |> inc(step=2) == 7;         // true: `|>` binds tighter than `==`
Box(42);                       // Box(value=42)
```

### Value-dispatched trait invocation

Projecting `T.op` from a *trait* `T` yields the [*trait dispatcher*](01_data_model.md#trait-dispatchers) for `T` and field label `op`. The projection is *pure* and terminating. It succeeds independently of the current implementations or the fields of any interface. Field access on *records* and *struct-values* and explicit implementation lookup `T[N]` follow their ordinary rules.

To call a *trait dispatcher*:

1. Evaluate the callee and supplied arguments once in ordinary call order. A pipe evaluates its left operand first and prepends that value as the first positional argument.
2. The call MUST supply at least one positional argument and MUST NOT use a record spread. Let `v` be the first positional value. Look up the registered implementation `T[N]` where `N` is the intrinsic *nature* of `v`, using the registry state after argument evaluation. The implementation MUST exist. A *nature* supplied as `v` dispatches on the *nature-of-natures*.
3. The implementation MUST have a field `op` whose value belongs to the *callable trait*. Its *positional order* MUST have a first parameter, and the caller MUST NOT supply that parameter by name. Thus `v` fills the first positional parameter. Place all arguments by the ordinary rule for named field reservation and positional placement.
4. Complete the argument record with the selected *callable*'s defaults, validate it against that *callable*'s parameter space, and invoke the *callable* once. Its outcome and effects determine the outcome and effects of the call after argument evaluation.

> [!Note]
> `a |> _Orderable.le(b)` selects the implementation using `a` and passes both values to it. The selected operation requires `b` to share `a`'s *nature*. Explicit lookup permits named-only calls such as `_Orderable[_nature(of=a)].le(left=a, right=b)` and access to data fields. A lambda with explicit parameters and a result constraint can adapt a dispatcher call to a *signature*.

```chirp
let compare(pos a: int, pos b: int): bool {
    return a |> _Orderable.le(b);
}
let callback: (pos a: int, pos b: int) -> bool = compare;
```

## Conditional evaluation and iteration

An `if` or `else` branch and a `while` or `for` body each require a *control body* (`{ ... }` or a nested `if`, `while`, `for`, `match`, or `do`), and `else` associates with the nearest eligible `if`. Because every *control body* ends in `}`, a value-producing `if` expression ends at its closing `}` and any following postfix or binary operator binds outside it.

A `match` arm MUST have the form `selector => statement`, where `selector` is parsed as `<disjunction>`. Evaluate the `match` subject once in a value context and save the resulting *value*. Visit arms in source order:

- Evaluate each reached `selector` once in a value context; it MUST yield a *set* (write `{expr} => ...` or `==expr => ...` to match a single *value* by *sameness*).
- Test the saved subject *value* against that *set* once. On `true`, evaluate the arm body and end the search. On `false`, proceed to the next arm.

The arms must be exhaustive over the subject's *constraint*. Reaching the end without a match is an **error** in Dynamic Chirp.

### `if` expressions and statements

Evaluating `if (cond) then_body [else else_body]`:

1. Evaluate `cond` in a value context; the yielded *value* MUST *belong* to the boolean *nature*.
2. If `cond` yields `true`, evaluate `then_body` in the enclosing context (value or statement).
3. If `cond` yields `false`, evaluate `else_body` if present (in the enclosing context); otherwise complete normally without a *value*.

An `if` without `else`, or an `if ... else ...` with at least one action branch, is a statement. When both branches are value-form bodies, `if (cond) then_body else else_body` is an expression whose *constraint* is the union of the reachable branches' *constraints*.

### `while` loops

Evaluating `while [#label] (cond) body`:

1. Evaluate `cond` in a value context; the yielded *value* MUST *belong* to the boolean *nature*.
2. If `cond` yields `false`, exit the loop normally without a *value*.
3. If `cond` yields `true`, evaluate `body` in a statement context. On normal fallthrough or a `continue` targeting this loop, repeat from step 1. On a `break` targeting this loop, exit the loop normally without a *value*.

### Control transfers (`return`, `break`, `continue`)

`return`, `break`, and `continue` are diverging expressions (with *value-range* `{}`), usable in both expression and statement contexts:

- `return [expr]` MUST appear within a lambda or named function body (not at module top level). When `expr` is present, evaluate `expr` in a value context and return its *value* from the innermost enclosing lambda (checking any result *constraint*). Bare `return` completes the innermost enclosing lambda normally without a *value* (which is an **error** if that lambda has a result *constraint* or was invoked in a value context).
- `break [#label] [expr]`:
  - Without `#label`, `break` MUST NOT carry `expr` and targets the innermost enclosing `while` or `for` loop (not crossing a lambda boundary).
  - With `#label`, `break` targets the innermost enclosing `do`, `while`, or `for` construct bearing `#label` (not crossing a lambda boundary). Supplying `expr` is permitted ONLY when targeting a `do` block; it evaluates `expr` in a value context and exits that `do` block with that *value* (checking any `: C` constraint on the block). Bare `break #label` exits the targeted loop or statement `do` block without a *value* (which is an **error** if the targeted `do` block is in a value context or has `: C`).
- `continue [#label]` targets the innermost enclosing `while` or `for` loop (or the innermost enclosing loop bearing `#label`, not crossing a lambda boundary). Targeting a `do` block with `continue` is an **error**.

### Collection and set loops

`for (x in source)` traverses a collection using the [enumeration protocol](04_bootstrapped_environment.md#enumeration-protocol). `for (x ∈ source)` additionally checks that the source is a set and that each yielded element belongs to it. The ASCII spelling `_in` is equivalent to `∈`.

1. Evaluate the source expression exactly once. For the set form, check the set requirement first. Require a successful enumerability test, then call `start` once. Failure of either requirement is an **error**.
2. Test `can_deref` on the current cursor. False ends the loop without yielding a value. Otherwise invoke `deref` once using the successful guard. In the set form, test whether the result belongs to the original source in the current registry state. False is an observed contradiction of the enumeration **obligation**. Divergence, **panic**, or **error** from the test propagates. Bind the element to a fresh immutable local under ordinary lexical shadowing rules. The collection form performs only protocol traversal, including when the source is a set.
3. Evaluate the body in statement context. Fallthrough and a continue targeting this loop advance the cursor exactly once with `next` before resuming the test. A break targeting this loop exits. A return, outer transfer, divergence, **panic**, or **error** propagates. These exits do not advance the cursor.

The live cursor's protocol domain must survive registry extensions between the guard and advance. This is a cursor **obligation**. A loop needs no finiteness certificate, and a certificate covers protocol traversal without certifying the set form's additional test.

The fresh local MAY use the sound result range of the selected dereference operation over the receiver record or a stable wider constraint. The set form also establishes the element's belonging to the source while the fact remains valid. Persistent uses must satisfy [registry stability](02_exec_model.md#registry-stability-of-constraints).

> [!Note]
> `for (x in [2, 2])` visits 2 twice. The set form on this sequence is an error. Both forms visit 1, 2, 3 over `{3, 1, 2}`. A break on the first value of `for (x ∈ >=5)` visits only 5.
>
> If a body registers `T` for `int` while traversing `{1, 2} ∩ ~T`, the set form traps if the cursor subsequently yields an integer.

## Modules and the initial environment

A successful ordinary module initialization exports a plain record keyed by the names of the visible top-level public bindings. A private declaration that shadows a public binding removes that name from the export record. With no exports the result is the empty record. Export records use ordinary record sameness. Private mutable bindings MAY be used during staging.

The bootstrap provides `_import(pos key: string, format: string = "chirp")`. With format `"chirp"`, the key MUST be a nonempty slash-separated path. At each location, try the exact path and then, unless the key already ends in `.chirp`, try appending `.chirp`. Select the first regular file.

- Look up an absolute key directly.
- Resolve keys with a first component of `.` or `..` only against the directory of the lexical import site. For an in-memory entry use its configured base directory, which defaults to the working directory at entry.
- Resolve keys beginning with `std/` only against the configured library root containing the standard library directory.
- For other keys, try the directory of the lexical import site, the environment's ordered search roots, then the entry working directory.

Missing files, unreadable selected files, and unknown formats are **errors**. Only a lexical import site in privileged bootstrap code MAY use format `"__chirp_boot"`. Ordinary modules MAY use reserved identifiers and MUST NOT define them.

The lexical site of a native operation is the call expression or source construct invoking it. Native forwarding, including `_invoke`, preserves that site until execution enters a source body. Calls from that body use their own lexical sites. This governs import resolution, bootstrap privilege, origin minting, and registry authority. A stored native value carries no invocation site.

An environment keys modules by canonical file path, resolving dot components and symbolic links, including for the entry file. Modules initialize in their own lexical scopes and share the environment's trait registry. Importing a module already active on the same initialization chain is an **error**. A successful initialization is cached and later imports return its export record without executing the module again.

If initialization fails, discard the failed module's scope and publish no exports. Completed effects and successfully initialized dependencies persist. A subsequent import retries from the beginning. Definition sites retain their canonical module and site identity on retry. Each mint operation still creates a fresh origin, so retries MAY encounter ordinary registration conflicts.

## Recursive groups

A `mutual { k1 [: C1] = e1, ... }` expression defines a finite, non-empty *recursive group* ([Recursive groups](01_data_model.md#recursive-groups)) and yields a *record* mapping each declared field identifier to its resolved *value* ([Evaluating a recursive group](02_exec_model.md#evaluating-a-recursive-group)).

### Scope and uniqueness rules

- Field identifiers declared in a `mutual { ... }` expression MUST be pairwise distinct.
- Every declared field identifier is in scope as an *immutable* *binding* throughout all entries of the `mutual { ... }` expression, shadowing any outer *binding* of the same name.
- Outer *bindings* referenced inside `mutual { ... }` are captured by value when the `mutual` expression is evaluated.
- A nested `mutual { ... }` expression introduces its own inner scope and may reference knots of an enclosing `mutual { ... }` expression.

```chirp
let calc = mutual {
    Add  = struct { left: Expr, right: Expr },
    Neg  = struct { inner: Expr },
    Expr = int ∪ Add ∪ Neg,
    eval : (e: Expr) -> int = fn(e: Expr) => match (e) {
        int => e,
        Add => eval(e=e.left) + eval(e=e.right),
        Neg => -eval(e=e.inner),
    },
};

let term = calc.Add(
    left  = 10,
    right = calc.Neg(inner = 3),
);
calc.eval(e=term); // 7
```

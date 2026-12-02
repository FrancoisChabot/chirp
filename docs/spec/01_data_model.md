# Chirp: Data model

> [!Note]
> A *nature* identifies what a value is. A *constraint* describes the values a binding can hold or a computation can yield.

> [!Note]
> Some of these definitions are unavoidably circular, so we are forced to use some terms before introducing them. The later definitions still fully apply even when used out-of-order.

This chapter defines the data model with respect to a fixed state of the *trait registry*—which is the complete data model once an environment is frozen (including throughout Static Chirp). How execution manages *bindings*, evaluates *invocations*, and mutates an open *trait registry* during staging is defined in the [execution model](02_exec_model.md).

## Values

A *value* is the unit of data in Chirp.

- Every *value* has exactly one intrinsic *nature*.
- *Values* are immutable and well-founded (finitely constructed from their formation rules).
- *Values* have no lifetime: a *value* exists whenever its formation rules admit it.

### Sameness

*Sameness* is an intrinsic equivalence relation (reflexive, symmetric, and transitive) over *values*, dispatched through the built-in *sameness trait*.

- If both *values* are *natures*, they are the *same* if and only if the *nature-of-natures*' *implementation* of the *sameness trait* deems them the *same*.
- Otherwise, the two *values* are the *same* if and only if:
  - Their *natures* are the *same*; and
  - That *nature*'s *implementation* of the *sameness trait* deems the two *values* the *same*.
- *Sameness* is *pure*, always terminates, and never depends on the state of the *trait registry*.

> [!Note]
> - *Natures* need a special case; otherwise comparing the *nature-of-natures* against itself would recurse infinitely.

#### Sameness by origin and components

*Values* whose *sameness* is governed by origin and components share the same logic:

- *Origin* identifies the definition from which the *value* arises. *Struct-definitions*, *enum-definitions*, and *traits* each carry a *value* of the built-in *origin nature* as their *origin*.
- Each *nature* specifies which components participate in the comparison.
- Two such *values* are the *same* if and only if their *origins* are the *same* and their corresponding components are the *same*.

> [!Note]
> Distinct kinds of *natures* (such as *struct-definitions* and *enum-definitions*) remain disjoint even when constructed with the *same* *origin* token. Likewise, *traits* have the *trait nature* and are never the *same* as any *nature*.

## Computations

A *computation* is a *value* that encapsulates executable behavior and can be [*invoked*](02_exec_model.md#invocation).

- Every *computation* has the built-in *computation nature*.
- Every *computation* has:
  - A *parameter space*, which is a *shape* (with one field per parameter).
  - *Parameter defaults*, which is a *record* mapping a subset of the *parameter space*'s declared field identifiers to default *values*. Each default *value* MUST *belong* to its field's *constraint*.
  - A *result declaration* as specified for [signatures](#signatures).
- Within a *computation*, each outer *binding* it refers to resolves to the *value* that *binding* held when the *computation* was created (its *captured value*), not the *binding* itself.
- *Computations* use [sameness by origin and components](#sameness-by-origin-and-components). The compared components are:
  - The *parameter space*.
  - The *parameter defaults*.
  - The *positional order* and the *result declaration*, compared as for [signatures](#signatures).
  - The sequence of *captured values* in a fixed order for that origin, one per outer *binding* it refers to.
- The *computation nature* implements the *callable trait*.

> [!Note]
> *Computations* are the conceptual model for executable behavior, not only first-class lambdas. An expression in a higher layer that does not reassign outer *bindings* can be understood as a *computation* whose *parameter space* has one field for each outer *binding* it reads: at a given program point, the flow-refined state of those *bindings* defines a *subset* `P` of that *parameter space*, and the expression's *constraint* is its *value-range* over `P`. Local control flow and reassignments operate directly on the *mutable* *bindings* of the enclosing *invocation* rather than through by-reference captures.

### Value-ranges

A *value-range* describes the *values* a *callable* can yield for a given *set* of *arguments*.

- The *argument* *set* is a *subset* of the *callable*'s *parameter space*.
- A program-supplied range operation has the following **obligation** whenever it returns a *set*. For every *argument* *belonging* to the supplied *subset*, if the *invocation* completes normally and yields a *value*, that *value* *belongs* to the returned *set*.
- A *value-range* MAY include *values* that no such *invocation* yields.
- A program that explicitly requests a *value-range* can observe the returned *set*. Whether the *callable* is a *predicate* or satisfies the result condition of a *signature* depends on how it behaves when *invoked*.

> [!Note]
> A *universal set* is always a valid *value-range*. If no *invocation* on the supplied *arguments* yields a *value*, any *set* is a valid *value-range*, including the *empty set* `{}`.

### Value producers

A *callable* is a *value producer* over a *set* of valid *arguments* if every *invocation* on those *arguments* yields a *value* whenever it completes normally. With no domain specified, this condition applies over its entire *parameter space*.

> [!Note]
> This requirement applies only to normal completion, so a *computation* that always diverges or **panics** (with the empty *value-range* `{}`) is a *value producer*. This allows `if (c) 12 else abort()` to act as a *value producer* with the *value-range* `{12} ∪ {} = {12}`.

### Predicates

A *predicate* is a [*pure*](02_exec_model.md#side-effects-and-purity) *callable* that yields `true` or `false` whenever an *invocation* on a valid *argument* completes normally.

Where a *predicate* is required, its guarantees MUST be established over the applicable domain.

## Natures

A *nature* identifies what a *value* is, and is itself a *value* that can be passed around and compared.

- Every *value* has exactly one intrinsic *nature*.
- All *natures* share the same *nature*: the built-in *nature-of-natures*.
- The *nature-of-natures* implements the *set trait*: a *value* *belongs* to a *nature* `N` if and only if its intrinsic *nature* is the *same* as `N`.
- *Natures* use [sameness by origin and components](#sameness-by-origin-and-components). Distinct kinds of *natures* (such as built-in *natures*, *struct-definitions*, and nature kinds introduced by higher layers) have disjoint *origins* and are therefore never the *same*.

## Traits

A *trait* is a *value* describing an *interface* that *natures* can *implement*.

- Every *trait* has the built-in *trait nature*.
- The *trait nature* implements the *set trait*: a *value* *belongs* to a *trait* `T` if and only if its intrinsic *nature* *implements* `T`.
- Every *trait* has an *interface factory*, which is a *pure* *value producer*:
  - Its *parameter space* is a one-field *shape* accepting every *nature*, with no *whole-record predicate*.
  - On normal completion, it MUST yield a *struct-definition*.
- *Traits* use [sameness by origin and components](#sameness-by-origin-and-components). The compared component is the *interface factory*.

```chirp
let addition = trait(Self) {
    zero: Self,
    add: (left: Self, right: Self) -> Self,
};

impl addition for int {
    zero = 0,
    add(left: int, right: int) => left + right,
}

let z = addition[int].zero;
```

- Surface `trait(Self) { ... }` lowers directly to `_make_trait` with an interface factory `fn(Self: _nature) => struct { ... }`, supplying a stable definition-site *origin* for the trait, its factory, and its interface *struct-definition*.
- Surface `impl T for N { ... }` evaluates `T` (which MUST be a *trait*) and `N` (which MUST be a *nature*), resolves `T`'s *interface* for `N`, constructs the *implementation* *struct-value* from its entries (accepting both `name = expr` and method-shorthand `name(params) [: R] => body` / `name(params) [: R] { ... }`), and registers it in the *trait registry* as with `_implement`.
- The *trait nature* implements the *indexable trait* (`_Indexable`): for a *trait* `T` and index `k`, `can_index` yields `true` if and only if `k` is a *nature* that *implements* `T`, and `T[N]` yields the registered *implementation* *struct-value* of `T` on `N` (raising an **error** if `N` is not a *nature* or does not *implement* `T`).

A *nature* *implements* a *trait* when the trait is the intrinsic [sameness trait](#sameness-1), or an *implementation* is present for that `(trait, nature)` pair in the execution environment's *trait registry*.

- For each `(trait, nature)` pair, [interface resolution](02_exec_model.md#interface-resolution) is *pure*. Once resolved, the *interface* is the *same* *struct-definition* throughout the environment’s permitted registry extensions.
- An *implementation* MUST be a *struct-value* of the *trait*'s *interface* for that *nature*.
- An *implementation* applies to every *value* of that *nature*.

(For populating, sealing, and freezing an open *trait registry*, see [Open trait registry and staging](02_exec_model.md#open-trait-registry-and-staging).)

### Trait dispatchers

A *trait dispatcher* is an opaque *value* of a distinct built-in *nature*. Its components are a *trait* and a field label. Two *trait dispatchers* are the *same* if and only if their traits are the *same* and their field labels are equal under the lexical identifier rules.

The dispatcher *nature* is permanently excluded from the *callable trait*. A *trait dispatcher* belongs to no *signature*. It can be stored and passed like any other *value* and invoked by [intrinsic call syntax](03_core_language.md#value-dispatched-trait-invocation).

### Built-in traits

#### Sameness

The *sameness trait*:

- Is automatically *implemented* for every *nature* according to that *nature*'s intrinsic *sameness* rule.
- Is reflexive, symmetric, and transitive.
- Is *pure*, always terminates, and is independent of the *trait registry*.
- MUST NOT be manually *implemented* or overridden for any *nature*.

#### Set

The *set trait* is a fixed, non-overridable intrinsic *value* available before bootstrap, with built-in *implementations* for all built-in set *natures*, `_nature`, `_trait`, and *the any set*. Those built-in *implementations* MUST NOT be overridden. User-defined *natures* MAY *implement* the *set trait* through `_implement`.

The *set trait* requires two operations:

- `belongs`:
  - MUST be a [*predicate*](#predicates).
  - Takes the *set* and a candidate *value*.
  - On normal completion its Boolean answer agrees with [belonging](#sets).
- `belongs_range`:
  - MUST be a *pure* *value producer*.
  - Takes the *set* and a *set* of candidates.
  - On normal completion yields one of the three enumerated sets `{true}`, `{false}`, or `{true, false}`.
  - MAY include an outcome that no candidate yields.

An *implementation* of the *set trait* has the following **obligations**:

- `belongs` respects *sameness*: if `x` and `y` are the *same*, `belongs` has the same outcome (yields `true`, yields `false`, diverges, **panics**, or triggers an **error**) for both.
- For each candidate belonging to the supplied set, the answer from `belongs_range` contains `true` if the candidate belongs to the receiver and `false` otherwise. This bounds both mathematical answers and every Boolean the test can yield. With no candidates any of the three answers is sound.

If `belongs_range` yields `{b}`, every such test that completes normally yields `b`. Replacing a test with `b` also requires establishing that the test completes normally.

> [!Note]
> If `belongs_range` yields `{true, false}`, the `belongs_range` **obligation** is necessarily fulfilled.

#### Callable

A *callable* is a *value* whose *nature* *implements* the *callable trait*. The *callable trait* is a fixed, non-overridable intrinsic *value* available before bootstrap, with built-in *implementations* for `_lambda` and `_nature`. Those built-in *implementations* MUST NOT be overridden. User-defined *natures* MAY *implement* the *callable trait* through `_implement`. The *callable trait* generalizes *invocation* beyond *computations* (for example, to *natures* acting as constructors or user-defined callable *struct-values*).

The *callable trait* requires five operations:

- `param_space`:
  - MUST be a *pure* *value producer*.
  - Takes the *callable* (`pos self`).
  - Yields a *shape* (the *callable*'s *parameter space*).
- `param_defaults`:
  - MUST be a *pure* *value producer*.
  - Takes the *callable* (`pos self`).
  - Yields a *record* (the *callable*'s *parameter defaults*). Every key MUST name a declared field of `param_space`, and its *value* MUST *belong* to that field's *constraint*.
- `param_order`:
  - MUST be a *pure* *value producer* (with default `fn(pos self: Self) => []` on `_Callable`'s interface).
  - Takes the *callable* (`pos self`).
  - Yields a `_seq` of distinct `_label` values (`_seq_of(_label)`), each naming a declared field of `param_space`, defining the *callable*'s *positional order*. Its result MUST remain the *same* across *permitted extensions* of the *trait registry*.
- `result_space`:
  - MUST be a *pure* *value producer*.
  - Takes the *callable* (`pos self`) and a *set* `P` of candidate *arguments* (`params`, a *subset* of its *parameter space*).
  - Yields a *set* (the *callable*'s *value-range* over `P`).
- `invoke`:
  - Takes the *callable* (`pos self`) and an *argument* (`params`) *belonging* to `param_space`.
  - Executes the *callable*: it MAY produce *side-effects*, MAY diverge or **panic**, and on normal completion yields either exactly one *value* or no *value*.

A program-supplied `result_space` has the [value-range **obligation**](#value-ranges) for every candidate set `P` within the *parameter space*.

A *callable* is a *value producer* over a *subset* `P` of its *parameter space* if and only if every *invocation* with an *argument* *belonging* to `P` yields a *value* whenever it completes normally.

For the *computation nature*, `param_space`, `param_defaults`, `result_space`, and `invoke` correspond directly to each *computation*'s own *parameter space*, *parameter defaults*, *value-ranges*, and *invocation*.

For the *nature-of-natures*, when the receiver is a *struct-definition* `S`:

- `param_space` yields `S`'s underlying *shape*.
- `param_defaults` yields the *record* mapping the names of `S`'s defaulted slots to their default *values* (the empty *record* if no slot has a default).
- `result_space` over a *subset* `P` of `S`'s underlying *shape* yields a sound *value-range* contained in `S` (and `{}` when `P` is empty; an implementation MAY yield a tighter *subset* of `S`).
- `invoke` is a *pure* *value producer* over `S`'s underlying *shape*: given an *argument* `args` *belonging* to `S`'s underlying *shape*, it projects `S`'s declared slots from `args` (ignoring any additional fields or members) and yields the unique *struct-value* of `S` with those members.

Invoking `param_space`, `param_defaults`, `result_space`, or `invoke` on a *nature* that is not a *struct-definition* is an **error**.

(For how *calling* relates to *invocation*, see [Invocation](02_exec_model.md#invocation).)

#### Dereferenceable

A *dereferenceable* is a *value* whose *nature* *implements* the *dereferenceable trait*.

The *dereferenceable trait* requires two operations:

- `can_deref`:
  - MUST be a [*predicate*](#predicates).
  - Takes a single argument `{self = v}` where `v` has the implementing *nature*.
  - Yields `true` if `v` currently designates a readable target *value*, and `false` otherwise (for example, a past-the-end iterator or empty handle).
- `deref`:
  - MUST be a *pure* [*callable*](#callable) that is a *value producer* over every `{self = v}` where `v` has the implementing *nature* and `can_deref` yields `true`.
  - Takes `{self = v}` and yields the target *value* designated by `v`.

An *implementation* of the *dereferenceable trait* has the following **obligations**:

- `can_deref` respects *sameness*: if `x` and `y` are the *same*, `can_deref` has the same outcome for both.
- `deref` respects *sameness*: if `x` and `y` are the *same* and `can_deref` yields `true`, `deref` has the same outcome for both and, on normal completion, yields *same* *values*.

> [!Note]
> Because `deref` is a *callable*, its `result_space` operation supplies a sound *value-range* of dereferenced targets for any candidate subset of the implementing *nature*. No separate range operation is required on the trait.

#### Indexable

An *indexable* is a *value* whose *nature* *implements* the *indexable trait*.

The *indexable trait* requires two operations:

- `can_index`:
  - MUST be a [*predicate*](#predicates).
  - Takes `{self = v, index = k}` where `v` has the implementing *nature* and `k` is any *value*.
  - Yields `true` if indexing `v` at `k` designates a readable *value*, and `false` otherwise.
- `index`:
  - MUST be a *pure* *callable* that is a *value producer* over every `{self = v, index = k}` where `v` has the implementing *nature* and `can_index` yields `true`.
  - Yields the *value* at `k` in `v`.

An *implementation* of the *indexable trait* has the **obligation** that both `can_index` and `index` respect *sameness* in both `self` and `index`.

## Sets

A *set* is a *value* whose *nature* *implements* the *set trait*.

- Every *set* determines an extension, the values that *belong* to it. For a user-defined set, a candidate belongs exactly when evaluating its `belongs` operation completes normally with `true`. Built-in sets have the belonging relations specified for them below, in the definitions of natures and traits, or in higher layers.
- An explicit belonging test evaluates the operation specified for the receiver. Tests against natures, traits, and enumerated sets always return their Boolean answer, using intrinsic nature, implementation lookup, and finite sameness checks respectively. A normal Boolean result gives the mathematical answer. Divergence, **panic**, or an **error** propagates to the caller. In particular, absence from an extension does not guarantee that testing will yield `false`.
- For every *set* `S` and *values* `x` and `y` that are the *same*, `x ∈ S` if and only if `y ∈ S`.

### Comparisons

All set comparisons are defined under the belonging relation above:

- A *set* `A` is a *subset* of a *set* `B` (`A ⊆ B`) if and only if every *value* that *belongs* to `A` also *belongs* to `B`.
- A *set* `A` is a *proper subset* of a *set* `B` (`A ⊂ B`) if and only if `A` is a *subset* of `B` and some *value* *belongs* to `B` and not to `A`.
- Two *sets* are *coextensive* if and only if each is a *subset* of the other.

(For internal set comparison proofs and the minimum proof floor, see [Establishing facts](02_exec_model.md#establishing-facts). Public set comparison operators and `_coextensive` are omitted in v0.1.)

> [!Note]
> - Equivalently, two *sets* are *coextensive* when exactly the same *values* *belong* to both.
> - Every *empty set* is a *subset* of every *set*, and every *set* is a *subset* of *the any set*.

### The any set

Every *value* belongs to *the any set*. It is a particular intrinsic *value* implementing the *set trait*, available before bootstrap binds any name to it.

## Built-in natures

Each built-in *nature* is a distinguished *value* that always exists.

Distinct built-in *natures* are never the *same*. Higher language layers may introduce additional built-in *natures*.

### Core natures

#### Booleans

- Its *values* are exactly `true` and `false`.
- Two booleans are the *same* if and only if both are `true` or both are `false`.

#### Records

- A *record* is a finite, unordered collection of key-value pairs.
- Each key is an identifier, and MUST be unique within its *record*.
- Each value is an arbitrary *value*.
- Two *records* are the *same* if and only if they have the same keys and their *values* at each corresponding key are the *same*.

#### Natures

- Its *values* are exactly all *natures*, including itself (see [Natures](#natures)).

#### Traits

- Its *values* are exactly all *traits* (see [Traits](#traits)).

#### Computations

- Its *values* are exactly all *computations* (see [Computations](#computations)).

#### Origins

- Its *values* are opaque, unforgeable *origin* tokens identifying either a syntactic definition site or a distinct minting event.
- Two *origins* are the *same* if and only if they identify the same syntactic definition site or the same minting event. Distinct syntactic definition sites and distinct minting events yield *origins* that are never the *same*.
- *Sameness* on *origins* is *pure*, always terminates, and never depends on the *trait registry*.
- *Origins* have no surface literal syntax and are created only as implicit definition-site tokens or via `_mint_origin`.

#### Sequences (`_seq`)

- A *sequence* (`[v0, ..., v_{n-1}]`, including `[]`) is a finite, ordered list of arbitrary *values* of the single built-in *nature* `_seq`.
- Two *sequences* are the *same* if and only if they have the same length and their elements at each index are pairwise the *same*.
- `_seq` implements `_Indexable`: `can_index(self, index)` holds if and only if `index ∈ int && 0 <= index && index < _seq_len(self)`.
- Fixed-arity positional constraints `has [C0, ..., C_{k-1}]` test that a *value* has *nature* `_seq`, has length `k`, and satisfies `v[i] ∈ Ci` left-to-right.
- Homogeneous sequence sets `_seq_of(C)` (of a dedicated built-in set *nature* implementing `_Set`) test that a *value* has *nature* `_seq` and every element *belongs* to `C` left-to-right (short-circuiting on `false`, so `[] ∈ _seq_of(C)` is `true` for every *set* `C`, including `{}`). `_seq_of(A) == _seq_of(B)` if and only if `A == B`. Internally, `has [C0, ..., Ck] ⊆ _seq`, `has [C0, ..., Ck] ⊆ _seq_of(D)` whenever every `Ci ⊆ D` (and `has [] ⊆ _seq_of(D)` unconditionally), `_seq ⊆ _seq_of(D)` whenever `_any ⊆ D`, `_seq_of(C) ⊆ _seq`, and `_seq_of(A) ⊆ _seq_of(B)` whenever `A ⊆ B`.

### Set natures

Enumerated sets, shapes, signatures, dereference sets, and recursive sets each have a distinct built-in *nature* implementing the *set trait* (with higher language layers adding *predicate sets*, *composed sets*, *range sets*, and *label sets*).

#### Enumerated sets

- An *enumerated set* lists finitely many *values* (possibly zero).
- A *value* *belongs* to an *enumerated set* if and only if it is the *same* as one of the listed *values*.
- Two *enumerated sets* are the *same* if and only if they are *coextensive*.

> [!Note]
> - Reordering or repeating entries preserves *sameness*.
> - The *enumerated set* with zero entries (`{}`) is an *empty set*.

#### Shapes

A *shape* is a *value* of the built-in *shape nature*.

- A *shape* has a finite set of fields and an optional *whole-record predicate* (also called an *invariant*).
- Each field pairs an identifier with a *constraint*, which MUST be a *set*.
- Each field identifier MUST be unique within its *shape*.
- The *whole-record predicate*, if present, is a *predicate* whose *parameter space* is the *shape* with the same declared fields and *constraints* and no *whole-record predicate* of its own.
- Testing whether a *value* `v` *belongs* to a *shape* proceeds in the following deterministic order:
  1. If `v` is neither a *record* nor a *struct-value*, the test yields `false` immediately.
  2. If any declared field identifier is absent from `v`, the test yields `false` immediately without evaluating any field *constraint* or the *whole-record predicate*.
  3. Declared fields are tested in canonical lexicographical order of their field identifiers (by Unicode code point order). For each field, its *value* is tested against its *constraint*:
     - If a field *constraint* test yields `false`, the shape test yields `false` immediately without testing remaining fields or the *whole-record predicate*.
     - If an evaluated field *constraint* test fails to complete normally (diverges or **panics**) or triggers an **error**, the shape test fails in the same way.
  4. If all field *constraint* tests yield `true` and a *whole-record predicate* is present, that *predicate* is *invoked* with the exact-field *record* mapping each declared field identifier to its corresponding field or member *value* in `v` (without retesting the field *constraints*); its outcome is the outcome of the shape test. If no *whole-record predicate* is present, the shape test yields `true`.
- Two *shapes* are the *same* if and only if:
  - They declare the same field identifiers; and
  - Their corresponding field *constraints* are the *same*, regardless of field order or definition site; and
  - Both lack a *whole-record predicate*, or both have one and the two *predicates* are the *same*.

> [!Note]
> The empty shape `has {}` admits every *record* and every *struct-value*.

```chirp
let named = has { name: string };
let span = has { min: int, max: int | min != max };
let person = struct { name: string, email: string };
let joe = person(name="Joe", email="joe@example.com");

{name="Joe", age=34} ∈ named;       // true
{age=34} ∈ named;                   // false: name is missing
{name=34} ∈ named;                  // false: 34 is outside string
joe ∈ named;                        // true
{min=0, max=10, step=2} ∈ span;     // true
{min=5, max=5} ∈ span;              // false: predicate is false
42 ∈ has {};                        // false
```

#### Signatures

A *signature* is a *set* of *callables* specifying the *calls* a caller may make and a *result declaration*. *Signatures* share a distinct built-in *nature* implementing the *set trait*.

- Every *signature* has:
  - An *input shape*, which MUST be a *shape*.
  - A *positional order*, a `_seq` of distinct `_label` values whose names are declared in the *input shape* (`[]` when only named arguments are admitted).
  - A *result declaration*. A *procedure declaration* supplies no result constraint. A *fixed declaration* stores a set. A *dependent declaration* stores a pure computation evaluated with an exact argument record to obtain a set. The [inferred value-range](#value-ranges) is a separate query.
- A *call* is admitted by a *signature* if and only if resolving its positional and named arguments against the *signature*'s *positional order* yields a *record* with the exact fields of the *input shape* (no missing fields and no additional fields) that *belongs* to that *input shape*.
- Mathematical belonging: a *value* `c` *belongs* to a *signature* if and only if:
  - Its *nature* *implements* the *callable trait*; and
  - For every argument *record* admitted by the *signature*, looking up `c`'s *parameter space* and *parameter defaults* and completing that *record* against them (see [Record completion](02_exec_model.md#record-completion)) both succeed (using `c`'s own defaults for any additional fields); and
  - Whenever the *signature*'s *positional order* `O_sig` is non-empty, `c`'s *positional order* `O_c` resolves under strict registry stability and, after removing from `O_c` every field declared in the *signature*'s *input shape* that is absent from `O_sig`, `O_sig` is a prefix of the remaining sequence; and
  - For a fixed declaration, every such invocation that completes normally yields a value belonging to the declared set.
  - For a dependent declaration, for each exact record admitted by the signature and each corresponding normal invocation of `c`, the signature's result computation MUST complete normally with a set in the return state, and the candidate MUST yield a value belonging to that set. Supply the signature's result computation with the exact record admitted by the signature. Any candidate declaration uses the candidate's completed record, including extra defaulted fields. This condition is pointwise in the admitted record and reachable return state.
- A *procedure signature* permits normal completion with or without a value.
- Two *signatures* are the *same* if and only if:
  - Their *input shapes* are the *same*; and
  - Their *positional orders* are the *same*; and
  - Their result declarations have the same form. Fixed declarations compare their sets by sameness. Dependent declarations compare their computations by ordinary computation sameness, including origin and captures.

(For evaluating `belongs` on a *signature*, see [Establishing facts](02_exec_model.md#establishing-facts).)

> [!Note]
> - Requiring a *value producer* whenever a *result constraint* is present ensures that calling a *value* constrained to `(v: u8) -> string` in a value context can never complete normally without supplying a `string`. A statement-only *computation* that completes normally without a *value* does not *belong* to `(v: u8) -> string` (or even `(v: u8) -> _any`), though it *belongs* to `fn((v: u8))`.
> - For `(v: u8) -> string`, every admitted *call* supplies `{v=...}` with `v ∈ u8`. A *computation* declared as `fn(v: int) => "hello"` *belongs* to `(v: u8) -> string` because `has { v: u8 } ⊆ has { v: int }`, it always yields a *value* on normal completion, and every yielded *value* *belongs* to `string` (established by `{"hello"} ⊆ string`).
> - A *signature* carries no defaults of its own, though *callables* *belonging* to it may have additional defaulted fields. For example, `fn(a: int, b: int = 0) => a + b` *belongs* to both `(a: int) -> int` and `(a: int, b: int) -> int`. A caller that needs to omit `b` on some *calls* and supply it on others can constrain the *binding* to their *intersection* `((a: int) -> int) ∩ ((a: int, b: int) -> int)`.
> - For a positional *signature* `(pos x: int) -> int`, `fn(pos x: int = 0) => x` and `fn(pos x: int, y: int = 0) => x + y` both *belong*, whereas `fn(x: int) => x` and `fn(pos y: int = 0, pos x: int) => x + y` do not, because their *positional orders* do not supply a positional argument to `x`.

### Parameter spaces (`_param_space`)

A *parameter space* is a first-class *value* of the built-in non-set *nature* `_param_space` bundling three components:

- `shape`: a `_shape` (declared parameter names, field *constraints*, and optional *whole-record predicate*).
- `order`: a `_seq` of distinct `_label` *values* naming the `pos`-marked parameters in source order (`[]` when none are marked).
- `defaults`: a `_record` mapping each defaulted parameter name to its default *value* (each default *value* MUST *belong* to its field's *constraint*; `_empty_record` when none are present).

Two `_param_space` *values* are the *same* if and only if their `shape`, `order`, and `defaults` are pairwise the *same*. `_param_space` does not implement `_Set`.

#### Dereference sets

A *dereference set* has a distinct built-in *nature* implementing the *set trait*. It is formed from a single operand `S`, called its *target constraint*, which MUST be a *set*.

- Mathematical belonging: a *value* `v` *belongs* to the *dereference set* `@S` if and only if:
  - `v`'s intrinsic *nature* *implements* the *dereferenceable trait*; and
  - Evaluating `can_deref` on `{self = v}` completes normally with `true`; and
  - Evaluating `deref` on `{self = v}` completes normally with a *value* `t` that *belongs* to `S`.
- Testing whether `v` *belongs* to `@S` proceeds in the following deterministic order:
  1. Check whether `v`'s *nature* *implements* the *dereferenceable trait*. If not, yield `false` immediately.
  2. *Invoke* that *nature*'s `can_deref` with `{self = v}`. If it yields `false`, yield `false` immediately. If it diverges, **panics**, or triggers an **error**, the belonging test fails in the same way.
  3. *Invoke* that *nature*'s `deref` with `{self = v}`. If it diverges, **panics**, or triggers an **error**, the belonging test fails in the same way.
  4. Test whether the yielded target *value* `t` *belongs* to `S`; its outcome is the outcome of the belonging test.
- Two *dereference sets* `@A` and `@B` are the *same* if and only if `A` and `B` are the *same*.

> [!Note]
> - `@_any` is the *set* of all *dereferenceable* *values* for which `can_deref` holds (in-bounds iterators and valid read-only handles).
> - `_Dereferenceable \ @_any` is the *set* of all exhausted or sentinel *dereferenceable* *values* (such as past-the-end iterators).
> - *Sameness* of *dereference sets* is purely structural (`(@A) == (@B)` iff `A == B`) and never consults the *trait registry*.

## User-defined natures

### struct

A *struct-definition* is a minimal *nature* over a *shape*.

- Every *struct-definition* has:
  - An underlying *shape*.
  - Optional default *values* for a subset of that *shape*'s fields.
  - A *positional order*, a `_seq` of distinct `_label` values naming slots of its *shape* (`[]` when only named construction arguments are admitted).
- A *struct-definition*'s slots are the fields of its *shape*, each with its field *constraint* and optional default *value*.
- Each default *value* MUST *belong* to its slot's *constraint*.
- A *struct-definition*'s *invariant*, when present, is the *whole-record predicate* of its *shape*.
- *Struct-definitions* use [sameness by origin and components](#sameness-by-origin-and-components). The compared components are:
  - The underlying *shape*.
  - The record mapping the names of defaulted slots to their default *values*.
  - The *positional order*.

```chirp
let vec3(pos of: _nature) => struct { x: of, y: of, z: of };
let vec3_alt = struct { x: int, y: int, z: int };

vec3(int) == vec3(int);  // true: same origin and components
vec3(int) == vec3(char); // false: same origin, different components
vec3(int) == vec3_alt;   // false: different origin, same components
```

#### Struct values

A *struct-value* is a *value* whose *nature* is a *struct-definition*.

- Every *struct-value* of a *struct-definition* `S` has one member for each slot of `S` (and no other members) and *belongs* to `S`'s *shape*.
- Successful [construction](#construction) from an exact-field record admits the unique value of `S` with those members. These formations account for all values of `S`. Mathematical satisfaction alone supplies no construction when a required test diverges or a required proof is missing.
- Two *struct-values* are the *same* if and only if their *struct-definitions* are the *same* and their corresponding members are the *same*.

> [!Note]
> Because every *struct-value* of `S` *belongs* to `S`'s *shape*, `S` is always a *subset* of its *shape*, each member *belongs* to its slot's *constraint*, and the members together satisfy the *invariant*, if present.

#### Construction

For a *struct-definition* `S` and a *record* `fields`, constructing a *struct-value* of `S` from `fields` completes and validates `fields` against `S`'s *shape* and defaults (see [Record completion](02_exec_model.md#record-completion)). On success, construction yields the corresponding *struct-value* of `S`; otherwise construction has the same failure outcome (**error**, divergence, or **panic**).

## Recursive groups

A *recursive group* defines a finite, non-empty collection of mutually referential *values*—each a *struct-definition*, a *computation*, or a *recursive set*—keyed by unique field identifiers.

- Every *recursive group* has:
  - A syntactic *origin* identifying the `mutual { ... }` definition site.
  - A sequence of *captured values* in a fixed order for that *origin*, one per outer *binding* referenced by the group (captured by value when the group is formed).
- Each *value* defined by a *recursive group* uses [sameness by origin and components](#sameness-by-origin-and-components):
  - Its *origin* is the group's *origin* paired with its field identifier (distinct entries of the same group have distinct *origins*, and *origins* of *recursive group* entries are disjoint from all other definitions).
  - Its compared components are the group's sequence of *captured values*.
- Once resolved:
  - A `_struct_nature` entry is a *struct-definition* (whose intrinsic *nature* is `_nature`) with the underlying *shape* and slot defaults supplied by [group resolution](02_exec_model.md#evaluating-a-recursive-group).
  - A `_lambda` entry has the built-in *computation nature* (`_lambda`), sharing the `param_space`, `param_defaults`, *value-ranges*, and *invocation* behavior of its resolved target *computation*.
  - A `_Set` entry is a *recursive set* (see below).

> [!Note]
> - Distinct `mutual { ... }` expressions in source code have distinct *origins* and therefore produce non-*same* definitions even if their bodies are identical. Calling a pure parameterized function such as `RoseTree(u8)` twice evaluates the same `mutual` *origin* with the *same* captured value `u8` and therefore yields the *same* *struct-definition*.
> - Every *struct-value* of any *struct-definition* is constructed bottom-up from already-constructed *values*, so *struct-values* and *records* never form runtime cycles.

### Recursive sets

A *recursive set* is a *value* of the built-in *recursive-set nature*, which *implements* the *set trait*.

- Every *recursive set* arises from a `_Set`-kinded entry of a *recursive group* and resolves to a target *set* `T`.
- Mathematical belonging: a *value* `v` *belongs* to a *recursive set* `S` if and only if testing `v` against `S` completes normally with `true`.
- Testing whether `v` *belongs* to `S` tests whether `v` *belongs* to `S`'s resolved target *set* `T` and has the same outcome (`true`, `false`, divergence, **panic**, or **error**).
- Two *recursive sets* are the *same* under the [recursive group](#recursive-groups) origin-and-components rule.

> [!Note]
> Defining mathematical belonging for a *recursive set* via normal completion with `true`—matching user-defined sets ([Sets](#sets)) and *predicate sets* ([03_core_language.md](03_core_language.md#predicate-sets))—keeps unguarded or contravariant self-references free of paradox: if `R` resolves to `~R`, testing `v ∈ R` diverges so `R` is *coextensive* with `{}`; if `BadFn` resolves to `(x: BadFn) -> {}`, testing a candidate callable triggers an undecided belonging **error** rather than a classical contradiction.

# Chirp: Execution model

## Evaluation and completion

Evaluating an expression or *invoking* a *callable* has one of four outcomes:

- **Normal completion with a value**: returns control normally while supplying exactly one *value*.
- **Normal completion without a value**: returns control normally while supplying no *value* (for example, a statement-only body or a *procedure* *invocation*).
- **Control transfer**: transfers control to an enclosing construct (`return`, `break`, or `continue`).
- **Abrupt termination or divergence**: raises an **error**, raises a **panic**, or diverges (never terminates).

An empty *value-range* `{}` admits normal completion without a value, control transfer, **panic**, and divergence; it rules out normal completion with any *value*.

- When a context requires a *value*, it is an **error** for evaluation to return control normally to that context without supplying exactly one *value*.

## Value and statement contexts

- A *value context* requires normal completion to supply exactly one *value*. If evaluation completes normally without a *value*, it is an **error**.
- A *statement context* requires no *value*. If evaluation completes normally with a *value*, that *value* is discarded while preserving any *side-effects*.

## Bindings and constraints

A *binding* holds a single *value* for the duration of its lifetime.

- *Bindings* are not *values*. They cannot be stored inside *values* or returned as *values*.
- Every *binding* has a *constraint*, which is a *set*.
- The *value* held by a *binding* MUST *belong* to its *constraint*.
- A *binding* is either *immutable* or *mutable*:
  - An *immutable* *binding* holds the *value* it was initialized with for its entire lifetime.
  - A *mutable* *binding* may be reassigned to hold a different *value* during its lifetime.

> [!Note]
> How *bindings* are scoped and when their lifetimes begin and end is determined by higher language layers (such as blocks, loops, and modules), subject to the [invocation rules](#invocation). Because *bindings* are not *values* and *computations* capture outer *bindings* only by value, mutability stays pragmatic without reference-lifetime tracking or aliasing hazards:
> - A *mutable* *binding* cannot be aliased across *invocations* or reassigned from another *invocation*.
> - Calling a *callable* can never silently mutate a caller's *mutable* *bindings*, so the identity of the held *value* persists until an explicit reassignment.
> - Local *mutable* *bindings* inside a *computation* (such as loop accumulators) are invisible outside that *invocation* and do not make the *computation* impure.
> - Updating composite data in a *mutable* *binding* conceptually rebinds it to a new *struct-value* (checked against its *constraint* and *invariant*); an implementation can reuse storage whenever all other bindings and captures continue to observe their original values.

On initialization, reassignment, struct slot binding, or lambda parameter binding, the supplied value MUST belong to the target constraint. The binding holds that value. This rule also applies when a slot or parameter takes its default value.

For construction and parameter binding, Dynamic Chirp checks the [whole-record predicate](01_data_model.md#shapes) on the completed candidate after the slot or field checks. Static Chirp MUST establish that validation cannot encounter an **error** on any reachable construction or call. Each reached slot, field, or predicate test must yield true whenever it returns normally. A proof of mathematical belonging alone does not license skipping a test that could diverge or **panic**. Once a value is known to be an instance, its invariant holds for its member values. Likewise, once a value is known to belong to a [shape](01_data_model.md#shapes), its declared fields or members satisfy their field constraints and the shape's predicate, if present, holds for their values. Thus the body of `fn(T: _nature, x | x ∈ T) => x` may rely on `x ∈ T`. After reassignment, facts about the binding must hold for its new value.

During staging, initialization, reassignment, construction, and invocation admission MUST establish [registry stability](#registry-stability-of-constraints) for persistent bindings, slots, and invariants as applicable. Invoking a shape's whole-record predicate during a belonging test uses [transient bindings](#transient-evaluation-of-predicates). Branch tests can use the current registry. A refinement MUST still hold in the state where it is used. If an intervening call could invalidate it through registration, sealing, or freezing, it must be re-established.

Static analysis uses the frozen registry. For a given trait and nature, both the presence and the absence of an implementation persist across compiled calls.

### Path assignment and compound assignment

For a path assignment `x<seg_1>...<seg_k> = rhs` (`k ≥ 1`) rooted at a *binding* `x`, where each segment `<seg_i>` is either a field/member access `.f_i` or a sequence index `[idx_i]`:

1. `x` MUST be an in-scope *mutable* *binding*.
2. Let `v_0` be the *value* currently held by `x`. For each `i` from `1` to `k`:
   - If `<seg_i>` is `.f_i`, `v_{i-1}` MUST be a *record* or *struct-value* having field or member `f_i`, with `v_i = v_{i-1}.f_i`.
   - If `<seg_i>` is `[idx_i]`, evaluate `idx_i` in a value context; `v_{i-1}` MUST be a `_seq` *value* and `idx_i` MUST satisfy `_Indexable`'s `can_index` (`idx_i ∈ int && 0 <= idx_i && idx_i < _seq_len(v_{i-1})`), with `v_i = v_{i-1}[idx_i]`.
3. Evaluate `rhs` in a value context, yielding `new_k`.
4. Reconstruct bottom-up from `i = k` down to `1`, forming `new_{i-1}` from `v_{i-1}` with `.f_i` or `[idx_i]` replaced by `new_i` (as a *record* with the same keys if `v_{i-1}` is a *record*, via `S`'s [construction rules](01_data_model.md#construction) if `v_{i-1}` is a *struct-value* of `S`, or as a new `_seq` with element `idx_i` replaced if `v_{i-1}` is a `_seq`).
5. Reassign `x` to `new_0` under the ordinary reassignment rules. If any step fails with an **error**, **panic**, or divergence, `x` MUST NOT be observed with a partially updated *value*.

For a compound assignment `<lvalue> <op>= <rhs>` (`<op>` in `{+, -, *, /, %}`):

1. Read the current *value* `cur_val` at `<lvalue>` (verifying mutability of the root *binding* and existence of every intermediate field or member along the path).
2. Evaluate `<rhs>` in a value context, yielding `delta`.
3. Evaluate `cur_val <op> delta` according to the semantics of `<op>`, yielding `updated`.
4. Perform the assignment `<lvalue> = updated` using the already-resolved root and intermediate *values*.

```chirp
let vec3 = struct { x: int = 0, y: int, z: int = 0 };
let fields = {y=1};
let depth(pos p: vec3) => p.z;

fields ∈ vec3;                         // false
depth(fields);                         // error
let v = vec3(...fields);               // x = 0, y = 1, z = 0
depth(v);                              // 0

let mixed : vec3 ∪ int = fields;       // error
let kept : vec3 ∪ {fields} = fields;   // binds fields itself

let has_y = has { y: int };
let record : has_y = fields;           // binds the record
let vector : has_y = v;                // binds the vec3 instance

let envelope = struct { position: vec3 };
envelope(position=fields);             // error
envelope(position=v);                  // valid
```

### Record completion

Given a *shape* `H`, a *record* of defaults `D` (mapping a subset of `H`'s declared field identifiers to default *values* *belonging* to their field *constraints*), and a supplied *record* `fields`, *record completion* proceeds as follows:

- Each supplied key in `fields` MUST name a declared field of `H`.
- Each omitted declared field of `H` MUST be present in `D`.
- Completing `fields` with the default *value* from `D` for each omitted field produces a candidate *record* with the exact fields of `H`.
- The candidate *record* MUST *belong* to `H`:
  - If the test yields `true` (and stability is established when the *trait registry* is open; see [Registry stability of constraints](#registry-stability-of-constraints)), completion yields that candidate *record*.
  - If it yields `false`, completion is an **error**.
  - If it diverges, **panics**, or encounters an **error**, completion has the same outcome.

## Invocation

- *Invoking* a *callable* applies `invoke` directly to an *argument*, which MUST *belong* to the *callable*'s *parameter space*. (When the *trait registry* is open, see [Registry stability of constraints](#registry-stability-of-constraints).)
- *Calling* a *callable* supplies a *record* of named arguments, resolves `param_space` and `param_defaults`, completes and validates that *record* against them (see [Record completion](#record-completion)), and *invokes* the *callable* with the resulting exact-field *record*.
- A *call* MAY supply a leading record spread `callee(...base)` or `callee(...base, k1 = e1, ..., kn = en)`:
  1. Evaluate `callee`, then `base` (which MUST yield a *record* or *struct-value* `b`, i.e. `b ∈ has {}`), then `e1`, ..., `en` in source order in value contexts.
  2. The override keys `k1`, ..., `kn` MUST be pairwise distinct.
  3. Form the argument *record* containing every field or member of `b`, with each `ki = vi` replacing `b`'s entry for `ki` if present or adding `ki = vi` if absent.
  4. *Call* `callee` with that argument *record* under the rule above.
- An *invocation* that does not encounter an **error** has one of three outcomes:
  - It completes normally, yielding either exactly one *value* or no *value*.
  - It diverges (fails to terminate).
  - It **panics** (terminates abnormally without returning control to the caller).
- During the *invocation*, for each declared field of the *parameter space*, the corresponding field or member of the *argument* is available as an *immutable* *parameter binding* whose *constraint* is that field's *constraint*. Any additional fields or members of the *argument* are ignored.
- The lifetime of every *binding* introduced during an *invocation* (including its *parameter bindings*) ends no later than the end of that *invocation*.
- A capture retains its *value* across calls. Calling a *callable* preserves the caller’s *mutable bindings*. A registry-dependent fact about a captured or bound *value* must hold in the state where it is used.

> [!Note]
> In Dynamic Chirp, encountering an **error** traps without returning control; Static Chirp rejects programs with reachable **errors**.

```chirp
let keep(T: _nature, x | x ∈ T) => x;
keep(T=int, x=3);       // the argument belongs to the parameter space
keep(T=int, x="abc");   // error: the invariant `x ∈ T` does not hold
```

### Forming and invoking a result-constrained lambda

Form the parameter space and defaults before forming the result declaration. In both `: R` for a lambda and `-> R` for a signature, the declared parameter names shadow outer bindings. Resolve lexical names, including inside nested forms, before classifying `R`:

- With no free reference to a declared parameter, evaluate `R` once in the surrounding scope. It MUST yield a set. Store that set as a fixed declaration.
- Otherwise, form a dependent computation with ordinary captures and immutable parameter bindings. Formation MUST establish purity. The computation receives the input shape's exact fields by name. Dynamic Chirp checks whether it produces a set when evaluating the declaration. Purity permits divergence and **panic**. Capture and registry rules apply through helpers.

In Dynamic Chirp, complete positional placement and defaults, check admission in the entry state, and retain the admitted parameter values. When the lambda body completes normally, an explicit return and a block tail follow the same rule for both result declarations:

1. Require a yielded value.
2. For a dependent declaration, evaluate its computation once with the retained values in the return state. Use the admitted fields without repeating the entry invariant. The computation MUST yield a set.
3. Test whether the body value belongs to the declared set in the return state. A false result is an **error**.

Body failure, divergence, and **panic** bypass the result computation. Failure, divergence, and **panic** from the result check propagate. A complete invocation is guaranteed to terminate only if its result computation and belonging test also terminate. A persistent use of its result must satisfy [registry stability](#registry-stability-of-constraints).

For Static Chirp's formation requirements, see [Dependent result constraints](05_static_analysis.md#dependent-result-constraints). For a fixed result declaration, establish that every admitted normal body return yields a value belonging to the declared set.

For `result_space` of a computation with a dependent declaration, an explicitly empty enumerated argument set MUST yield the empty set. For enumerated completed records and a declaration consisting solely of a parameter reference, if each referenced value is an intrinsic nature, the reported range MUST be a subset of their union. For a singleton argument set and another expression, an established, return-state-valid result set is a sound bound. Implementations MAY combine bounds over finite partitions or analyze the body. In other cases the universal set is permitted. A query need never run the body or speculatively evaluate an arbitrary result expression. Entry-state evaluation of the result expression alone cannot justify a bound after an effectful call.

### Side-effects and purity

An *invocation* MAY produce *side-effects*.

- Interacting with the external environment or mutating the *trait registry* during staging produces an *external side-effect*. External interactions include I/O and non-deterministic host operations. An *external side-effect* is a *side-effect* of the *invocation* that performs it and of every enclosing *invocation*.
- Reassigning a *mutable binding* introduced within an *invocation* is not a *side-effect* of that *invocation*; reassigning a *mutable binding* introduced outside an *invocation* is a *side-effect* of that *invocation*.
- Reading the *trait registry* has no *side-effect*. Registry reads include looking up or resolving an *interface*.

A *callable* is *pure* if both conditions hold:

- No *invocation* of the *callable* produces a *side-effect*.
- The *callable*, its *argument*, and the state of the *trait registry* at entry fully determine whether the *invocation* completes normally, diverges, **panics**, or encounters an **error**. On normal completion, they also determine whether the *invocation* yields a *value* and, if so, which *value* it yields.

## Expression properties

Describe the conservative information available about yielded values, side effects, and termination, including for expressions evaluated on demand.

## Interface resolution

The first request for the *interface* of an unresolved `(trait, nature)` pair in an environment *invokes* the *interface factory* on that *nature*. Registration follows the same rule when it makes the first request. Requesting a pair whose resolution is already in progress, directly or indirectly, is an **error**.

On normal completion the factory MUST yield a *struct-definition*. On success, every subsequent lookup of the pair in that environment returns the resolved *interface*. Divergence, **panic**, or an **error** propagates to the requester. Only success resolves the pair. Freezing preserves resolved interfaces. A first request after freezing follows the same resolution rule.

## Open trait registry and staging

During staging (Dynamic Chirp before freezing), an execution environment's *trait registry* is open and can change over time. Every fixed-registry definition in the [data model](01_data_model.md) applies with respect to the *current* state of the *trait registry*. *Sameness* never depends on the *trait registry*.

### Registration

- The *trait registry* records, for the execution environment, the open or sealed status of each *trait*, every registered `(trait, nature)` *implementation*, and every excluded `(trait, nature)` pair.
- Registering an *implementation* is a *side-effect* on the execution environment. It never alters any existing *value*, its *nature*, or its *sameness*.
- Registration is monotonic:
  - Once registered, an *implementation* cannot be removed or replaced.
  - Registering a different *implementation* for an already-registered `(trait, nature)` pair is an **error**.
  - Re-registering the *same* *implementation* is a no-op.
  - Registering an *implementation* of an excluded `(trait, nature)` pair is an **error**. This applies to every registration path, including `_implement` and bootstrap registration. Once `_implement` has received valid *trait* and *nature* arguments, it checks the exclusion before any interface resolution it initiates.
- A *permitted extension* of a registry state is any state reachable by zero or more valid registrations, exclusions, sealings, or a freeze.
- Which *values* exist may depend on the current state of the *trait registry* (for example, *struct-values*). A permitted registry extension can only add *values*; every previously existing *value* persists with the same *nature* and *sameness*.

```chirp
let int_addition = _interface_of(addition)(int);
_implement(
    trait=addition,
    on=int,
    impl=int_addition(
        zero = 0,
        add = fn(left: int, right: int) => left + right
    )
);
```

### Registry authority

Each definition site belongs to its defining module. A minted origin or minted finite nature belongs to the [lexical module](03_core_language.md#modules-and-the-initial-environment) of the mint operation. A definition constructed with an explicit origin inherits its owner. Intrinsic definitions belong to the privileged bootstrap. Calling a factory, importing, or re-exporting a value preserves ownership.

For registration or exclusion, the lexical module performing the operation MUST own either the trait or the implementing nature. This applies to intrinsic calls and implementation declarations. For sealing, the lexical module MUST own the trait or be the designated entry module. Apply these checks even to idempotent requests.

A module can implement its own trait for an imported nature. It can also call a helper whose body performs an authorized registration in its defining module. Calling a bare native exported by another module uses the caller's lexical site, including when forwarded through `_invoke`.

### Exclusion

- Excluding a `(trait, nature)` pair is a *side-effect* on the execution environment. It never alters any existing *value*, its *nature*, or its *sameness*.
- Exclusion is monotonic and permanent:
  - Once a `(trait, nature)` pair is excluded, that exclusion cannot be removed or replaced by an *implementation*.
  - Excluding a `(trait, nature)` pair that already has an *implementation*—including any intrinsic or built-in *implementation* (such as the intrinsic *sameness trait*, or built-in *implementations* of `_Set` and `_Callable`)—is an **error**.
  - Re-excluding an already-excluded `(trait, nature)` pair is a no-op.
  - Excluding an unimplemented `(trait, nature)` pair whose *trait* is already sealed (including in a frozen registry) is a no-op, because absence is already permanent.
- `_implements` yields `false` for an excluded pair, and every *value* of that *nature* fails the corresponding *trait* belonging test. Explicit [interface resolution](#interface-resolution) remains available under the ordinary rules.

### Sealing and freezing

- During staging, a *trait* is open to registration until sealed in that environment. A lookup observes the current *trait registry*.
- Sealing a *trait* is a *side-effect* on the execution environment that permanently closes registration for that *trait* across all *natures* in the environment. Adding a new *implementation* for a sealed *trait* is an **error**. Sealing it again or re-registering the *same* *implementation* is a no-op.
- Freezing an environment for compilation makes every *trait* sealed, including any first encountered after freezing. Static analysis and compiled dispatch use that same frozen registry, collapsing the data model to the fixed-registry model.

### Registry stability of constraints

Stability quantifies over every permitted extension of the current registry state, including changes observed indirectly by a *pure* *computation*.

- The following persistent commitments MUST hold (or yield the *same* *interface*) in every permitted registry extension; failure to establish this is an **error** at the corresponding operation:
  1. Binding initialization, reassignment, and *invocation* argument admission: the bound *value* remains in the *binding*'s *constraint*, and the *argument* remains in the *callable*'s *parameter space* (subject to the transient exception below).
  2. Default *value* definition (on a *struct-definition* or a *callable*'s *parameter defaults*): each default *value* remains in its field's *constraint*.
  3. *Record completion* (for *struct-value* construction or *calling* a *callable*): the completed candidate *record* remains in the target *shape*. Consequently, every *struct-value* of `S` permanently *belongs* to `S`'s *shape* and persists in every permitted registry extension.
  4. Fresh *trait* *interface* resolution: fresh resolution of that `(trait, nature)` pair yields the *same* *struct-definition* in every permitted registry extension. A previously resolved interface for the pair cannot serve as evidence for its own stability.
- A successful implementation lookup establishes a persistent fact. A failed lookup on a sealed *trait* establishes a persistent absence. A failed lookup for an excluded `(trait, nature)` pair also establishes a persistent absence in every permitted extension, even while the *trait* is open; the absence applies to that specific pair, while open lookups for other *natures* follow the ordinary rules.
- If any commitment above depends on an absent *implementation* of an open *trait* (other than an excluded `(trait, nature)` pair), directly or through another *computation*, the *trait* MUST first be sealed unless it can be established that the guarantee holds (or the *same* *interface* is yielded) even if the missing *implementation* is added.

> [!Note]
> - A program may form `~T` while `T` is open. A branch may test whether a *value* *belongs* to `~T`, `{ x: ~T | x != 0 }`, or `has { a: ~T | a != 0 }` while `T` is open. Storing that same *value* in a persistent *binding* or slot constrained to `~T` requires sealing `T` first. A slot constrained to `T` can accept the *value* as soon as its *nature* *implements* `T`.
> - The same sealing requirement applies to a persistent *binding* constrained to `{x | !(x ∈ T)}`. A *binding* constrained to `int ∪ (~T)` can hold `42` while `T` is open because `42 ∈ int` holds in every permitted extension.
> - While a *trait* `T` is open, an exact-field *record* may pass an ordinary current-state test against `has { x: ~T }` without yet corresponding to a *struct-value* of `struct { x: ~T }`. Sealing `T` (or freezing the registry) makes the absence permanent, allowing construction to succeed.

### Transient evaluation of predicates

When a *shape* belonging test *invokes* its *whole-record predicate* while the *trait registry* is open:

- The field *constraints* need only hold in the current registry state, so the projected *record* need only *belong* to the *predicate*'s *parameter space* in the current registry state.
- The *predicate*'s *parameter bindings* and any local *bindings* introduced within that *predicate* *invocation* are transient to that single *pure* test. Because a *predicate* is *pure* (so the *trait registry* cannot change while it runs) and yields only `true` or `false` (so no closure or *binding* carrying transient assumptions can escape), those transient *bindings* rely only on the current *trait registry*.
- This exception does not apply to *calls* or *invocations* made from within the *predicate*, explicit *struct-value* constructions, or *interface* resolutions: *calling* another *callable* (even a *pure* helper) follows the ordinary *call* and *binding* rules, which remain subject to permanent registry stability.

```chirp
// Suppose T is an open trait and int does not currently implement T:
let D = ~T;

// Inline: succeeds while T is open (transient current-registry parameter binding)
let inline_shape = has { x: D | x != 0 };
{x=42} ∈ inline_shape;                               // true

// Extracted helper with a registry-stable parameter constraint: succeeds while T is open
let non_zero(pos x) => x != 0;
let ok_shape = has { x: D | non_zero(x) };
{x=42} ∈ ok_shape;                                   // true

// Extracted helper repeating D on its parameter: error while T is open, because
// calling non_zero_d admits its argument and binds x: D under ordinary registry stability
let non_zero_d(pos x: D) => x != 0;
let err_shape = has { x: D | non_zero_d(x) };
{x=42} ∈ err_shape;                                  // error until T is sealed
```

### Effectful invocations and captures across registry states

While the *trait registry* is open, effectful *invocations* can transition the environment from an entry registry state `R_entry` to a return registry state `R_return` (a permitted extension of `R_entry`):

- Purity and side-effects: Registration, exclusion, sealing, and freezing are *side-effects*. Reading the *trait registry*—including looking up or resolving a registry-stable *interface*—is not a *side-effect*. A *pure* *callable*'s outcome depends only on the *callable*, its *argument*, and the current state of the *trait registry* (and its `R_return` is always `R_entry`). A *predicate*'s guarantees hold in each registry state.
- Value-ranges: For any entry state `R_entry` and any *subset* `P` of the *parameter space*, let `S` be any reported *value-range* over `P` in `R_entry`. For every *argument* *belonging* to `P` in `R_entry` whose *invocation* starting in `R_entry` completes normally in `R_return` yielding `v`, `v` *belongs* to `S` in `R_return`. Upon normal return, the caller may rely on `v ∈ S` holding in `R_return`; retaining that fact in a persistent *binding*, in a *struct-value*, or across subsequent effectful *invocations* is governed by [Registry stability of constraints](#registry-stability-of-constraints) in `R_return`.
- Signatures: In an entry state `R_entry`, mathematical belonging of `c` to a *signature* evaluates *callable trait* implementation, admitted argument *records*, `param_space` and `param_defaults` lookup, and argument *record completion* in `R_entry`, and evaluates any *result constraint* `R` in each *invocation*'s return state `R_return`.

> [!Note]
> - For a *pure* *computation*, `R_return` is always the same state as `R_entry`.
> - For an effectful *computation* that registers an *implementation* of an open *trait* `T` for `int` and yields `0`, reporting `T` as its *value-range* satisfies the **obligation** (since `0 ∈ T` holds in `R_return`), whereas reporting `~T` violates the **obligation** (since `0 ∉ ~T` in `R_return`).

### Registry stability of dereference sets

Because `v ∈ @S` checks for the *presence* (never the absence) of a `_Dereferenceable` *implementation* on `_nature(of=v)`:

- Once `v ∈ @S` holds in a registry state `R`, the `_Dereferenceable` lookup remains satisfied in every *permitted extension* of `R`.
- Consequently, committing `v ∈ @S` to a persistent *binding*, *struct* slot, or *invocation* argument while `_Dereferenceable` is open requires only that `can_deref`, `deref`, and the target test `t ∈ S` are registry-stable in `R`. It does NOT require sealing `_Dereferenceable`.
- Committing `v ∈ (~@_any)` (or any negative dependence on `v ∉ _Dereferenceable`) to a persistent commitment while `_Dereferenceable` is open requires sealing `_Dereferenceable`, unless `v`'s *nature* already *implements* `_Dereferenceable` (in which case `v ∈ ~@_any` depends only on `can_deref(self=v)` being `false` and registry-stable).

> [!Note]
> For a concrete iterator *nature* such as `str.Iter` that already *implements* `_Dereferenceable`, `at_eof = str.Iter \ @_any` depends only on `can_deref` (which is `pos < str.len(src)`), so binding an EOF iterator to `at_eof` is registry-stable even while `_Dereferenceable` remains open.

## Evaluating dereference and indexing

- Evaluating a dereference expression `*expr`:
  1. Evaluate `expr` in a value context, yielding `v`.
  2. `v` MUST *belong* to `@_any` (its *nature* MUST *implement* `_Dereferenceable`, and `can_deref(self=v)` MUST yield `true`).
  3. *Invoke* that *nature*'s `deref` on `{self = v}` and yield the resulting *value*.
- Evaluating an indexing expression `base[idx]`:
  1. Evaluate `base` in a value context, yielding `v`, then evaluate `idx` in a value context, yielding `k`.
  2. `v`'s *nature* MUST *implement* `_Indexable`, and `can_index(self=v, index=k)` MUST yield `true`.
  3. *Invoke* that *nature*'s `index` on `{self = v, index = k}` and yield the resulting *value*.

## Definition factories and origins

### Minting origins (`_mint_origin`)

Evaluating `_mint_origin()`:

- Takes no arguments (`param_space` is `has {}`, `param_defaults` is `{}`).
- Yields a fresh *value* of the *origin nature* distinct from every previously existing or future *origin*.
- Produces a generative *side-effect* on the execution environment. `_mint_origin` is NOT *pure* and MUST NOT be called in any context requiring *purity* (such as a *predicate* or a *trait*'s *interface factory*).

### Intrinsic factory operations

The execution model provides the following intrinsic definition-factory operations. Each nominal factory accepts an optional `origin` deduplication token whose default is a private internal *fresh-origin sentinel* (distinct from every *origin* *value*); `_make_shape` likewise uses a private internal *absent-invariant sentinel* (distinct from every *callable*) as the default for its optional `invariant` parameter.

#### `_make_shape(fields, invariant = <absent>)`

- `fields` MUST be a *record*. Every field *value* in `fields` MUST be a *set*.
- If `invariant` is not the absent sentinel:
  - Let `base_shape` be the *shape* with `fields` and no *whole-record predicate*.
  - `invariant` MUST be a *predicate* whose *parameter space* is the *same* *shape* as `base_shape` (see [Shapes](01_data_model.md#shapes)).
- Yields the *shape* (of *nature* `_shape`) with the declared fields and *constraints* of `fields`, and with `invariant` as its *whole-record predicate* when supplied (or no *whole-record predicate* when omitted).
- *Pure* (may perform *pure* registry reads when establishing that `invariant` is a *predicate*).

#### `_make_struct(shape, defaults = _empty_record, origin = <fresh>)`

- `shape` MUST have intrinsic *nature* `_shape`.
- `defaults` MUST be a *record*.
  - Every key in `defaults` MUST name a declared field of `shape`.
  - Every *value* in `defaults` MUST *belong* to its corresponding field's *constraint* in `shape`, establishing [registry stability](#registry-stability-of-constraints) when the *trait registry* is open.
- Origin resolution:
  - If `origin` is the fresh sentinel, mint a fresh *origin* (producing a generative *side-effect*, so this invocation is NOT *pure*).
  - Otherwise, `origin` MUST have intrinsic *nature* `_origin`; use `origin` directly (no *side-effect*; *pure* with respect to origin creation).
- Yields the *struct-definition* (of *nature* `_nature`, *belonging* to `_struct_nature`) with `(origin, shape, defaults)`.

#### `_make_enum(symbols, origin = <fresh>)`

- `symbols` MUST be a *set* that is established finite and enumerable (`_is_finite(symbols)` and `_is_enumerable(symbols)` both hold), whose elements all *belong* to `_label` (`symbols ⊆ _label`), and whose extension is registry-stable when the *trait registry* is open.
- Origin resolution follows the same rule as `_make_struct`: omitting `origin` mints a fresh *origin* (impure generative *side-effect*); supplying `origin ∈ _origin` uses it directly (*pure*).
- Yields the *enum-definition* (of *nature* `_nature`) with `(origin, symbols)`. When `symbols` is *coextensive* with `{}`, yields an empty *enum-definition* with no *values*.

#### `_make_trait(factory, origin = <fresh>)`

- `factory` MUST be a *pure* *value producer* whose *parameter space* is a one-field *shape* accepting every *nature* with no *whole-record predicate* (matching [Traits](01_data_model.md#traits)).
- Origin resolution follows the same rule as `_make_struct`: omitting `origin` mints a fresh *origin* (impure generative *side-effect*); supplying `origin ∈ _origin` uses it directly (*pure*).
- Yields the *trait* (of *nature* `_trait`) with `(origin, factory)`.

## Recursive groups

### Entry kinds

Each entry `k [: C_k] = rhs_k` of a `mutual { ... }` expression is classified statically into one of three kinds before any expression in the group is evaluated:

- **`_struct_nature`**: `rhs_k` is syntactically a `struct { ... }` literal. A `_struct_nature` entry MUST NOT declare a `: C_k` *constraint*.
- **`_lambda`**: `rhs_k` is syntactically a lambda literal (control-bodied or arrow-bodied `fn(...) ...`).
- **`_Set`**: any other expression `rhs_k`.

> [!Note]
> Syntactic classification before evaluation is required because an entry's `: C_k` *constraint* may itself reference sibling knots (for example `eval : fn((e: Expr) -> int) = ...`). A `_struct_nature` entry must be a direct `struct { ... }` literal so that the knot *itself* is the *struct-definition* rather than an alias of a separately minted *nature*. Non-set, non-struct, non-lambda *values* (such as integers or records) cannot form recursive knots and belong in ordinary `let` *bindings* outside `mutual`.

### Evaluating a recursive group

Evaluating a `mutual { ... }` expression resolves the *recursive group* eagerly in four phases before yielding its resulting *record*:

1. **Capture and mint:**
   - Capture every outer *binding* referenced anywhere inside the `mutual` expression by value (as in *computation* capture).
   - Mint one unresolved knot *value* for each declared field identifier `k` according to its static kind (`_struct_nature`, `_lambda`, or `_Set`), each carrying `(group_origin, k)` as its *origin* and the captured values as its compared components.
   - Bind all declared field identifiers in a fresh inner scope as *immutable* *bindings* holding their respective knot *values* (shadowing any outer *bindings* of the same names).
2. **Phase 1 — Evaluate formation descriptors:**
   - Evaluate the formation-time expressions of every entry in source order within the group scope. All formation-time evaluation MUST be *pure* (no *side-effects*), and when the *trait registry* is open MUST yield *same* descriptors across every permitted registry extension ([Registry stability of constraints](#registry-stability-of-constraints)).
   - While Phase 1 is in progress, knot *values* MAY be passed to *pure* helpers (such as `Vec(Node)` or `_make_struct(..., origin=...)`), compared for *sameness*, placed in composite *values*, and captured by *computations*. (`_natures_in_set(S)` on a knot *struct-definition* `S` is `{S}` immediately without inspecting `S`'s slots.)
   - Performing any operation during Phase 1 that inspects the unresolved internals of a knot *value* whose *recursive group* is still in progress—*invoking* a knot *computation* or querying its `param_space`, `param_defaults`, or `result_space`; constructing a *struct-value* of a knot *struct-definition* or querying its *shape* or defaults; or evaluating `belongs`, `belongs_range`, or `_natures_in_set` on a knot *recursive set*—is an **error**.
   - For each `_struct_nature` entry `k = struct { ... }`: evaluate its slot *constraints*, slot defaults, and optional `| predicate` to form `(shape_k, defaults_k)` without minting a separate *struct-definition*.
   - For each `_Set` entry `k [: C_k] = rhs_k`: evaluate `C_k` if present (defaulting to `_Set`; MUST yield a *set*) and evaluate `rhs_k` (MUST yield a *set* `T_k`).
   - For each `_lambda` entry `k [: C_k] = fn(...) ...`: evaluate `C_k` if present (MUST yield a *behavioral callable constraint*: `_Callable`, `_pure_fn`, a *signature*, or an intersection (`∩`) of *behavioral callable constraints*), and form the *computation* `target_k` (evaluating its parameter *shape*, defaults, and any inline result *constraint*, without executing its body or a dependent result computation).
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
     - Otherwise, if `target_j` carries an inline result *constraint* `R_j` ([Forming and invoking a result-constrained lambda](#forming-and-invoking-a-result-constrained-lambda)), `C_j` is the intersection of the *signatures* admitted by `target_j`'s parameter space and defaults with result *constraint* `R_j`.
     - Otherwise, `j` has no declared behavioral callable constraint (see [Establishing facts for recursive definitions](#establishing-facts-for-recursive-definitions)).
   - For each `_lambda` entry `k` in source order that has a behavioral callable constraint `C_k`, `target_k` MUST be established to *belong* to `C_k` under the inductive assumption that each `_lambda` knot `j` with a declared constraint *belongs* to `C_j` (and satisfying registry stability when the *trait registry* is open).
   - For a dependent declaration, the full-call signature uses the declared input shape and positional order. For each admitted omission of defaulted fields, project them out of the shape and order and complete the projected record with those defaults before checking admission and applying the dependent result expression. The induction on call depth requires valid recursive arguments and a valid result at each non-recursive return.
5. **Yield:**
   - Once all phases succeed, yield the *record* mapping each declared field identifier `k` to its resolved knot *value*.

> [!Note]
> - Separating Phase 2 (structs and sets) from Phase 3 (computations) ensures that validating a mutually recursive function such as `eval` can inspect `Expr`'s resolved union (for `match` exhaustiveness) and `Add`/`Neg`'s resolved slots (for `e.left`, `e.right`, `e.inner`), while still preventing Phase 1 descriptor formation from observing any unresolved knot.
> - Formation-time purity applies only to evaluating the descriptors in Phase 1; the executable body of a `_lambda` entry MAY perform *side-effects* when later *invoked* unless it is constrained to `_pure_fn`.

### Establishing facts for recursive definitions

- **Inductive callable proof:**
  - Because *signatures* constrain only *invocations* that complete normally ([Signatures](01_data_model.md#signatures)), assuming `j ∈ C_j` for each constrained `_lambda` entry `j` while establishing `target_k ∈ C_k` is sound by induction on call depth and requires no termination proof.
- **Unannotated recursive computations:**
  - For a `_lambda` entry with no declared `: C_k` (and no inline result *constraint*), an analyzer MAY propose a candidate *result constraint* `R` over an argument subset `P` (for example by evaluating non-recursive branches from initial range `{}`, widening yielded *values* to their intrinsic *natures*, and verifying that the body's *value-range* under `k ∈ _make_signature(input=P, result=R)` is a *subset* of `R` with valid self-call arguments). Any `R` verified by this inductive check is a sound *value-range* over `P`; if no tighter bound is established, `_any` remains a valid conservative *value-range*.
- **Purity of recursive computations:**
  - A subset of `_lambda` entries in a *recursive group* is *pure* if, assuming `j ∈ _pure_fn` for every `j` in that subset, each corresponding `target_j` is established *pure*.
- **Belonging ranges on *recursive sets*:**
  - Evaluating `belongs_range` on a *recursive set* `S` (with target `T`) MAY track active `(S, candidates)` queries and yield `{true, false}` upon encountering a cycle or resource limit.

## Establishing facts

When a rule requires establishing a fact, an implementation MAY use any sound proof. Every implementation MUST recognize the proofs required by the proof floor defined by higher layers. Replacing a prescribed evaluation with a proof MUST preserve its observable behavior, including side effects, divergence, **panic**, and **error**.

Internal [set comparisons](01_data_model.md#comparisons) (used wherever the language requires establishing inclusion, such as signature belonging) MUST recognize the mandatory proof floor: for two sets that are the *same*, inclusion holds; for two enumerated sets, inclusion is always decided by finite comparisons of their entries using *sameness*. Public set comparison operators (`⊆`, `⊂`) and `_coextensive` are omitted in v0.1.

A sufficient proof that a *callable* is a [predicate](01_data_model.md#predicates) establishes purity, value production over the applicable domain, and a sound *value-range* over that domain contained in `{true, false}`. A broader range leaves the Boolean result requirement open to other evidence.

Evaluating `belongs` on a [signature](01_data_model.md#signatures) is sound with respect to mathematical belonging: it yields `true` only when belonging is established and `false` only when non-belonging is established (for example, when the candidate does not *implement* the *callable trait*, has an incompatible *parameter space*, requires an extra parameter for which it supplies no default, or has a witness *invocation* violating its *result constraint*). If neither can be established, evaluating `belongs` is an **error**.

> [!Note]
> Separating mathematical belonging from executable `belongs` avoids requiring an impossible semi-decider for nontermination (e.g. a wrapper that runs an arbitrary computation `p` which can only return normally or diverge, and then yields `0` mathematically *belongs* to `fn(() -> string)` iff `p` diverges). In Dynamic Chirp, testing such an undecided wrapper against `fn(() -> string)` traps with an **error** rather than claiming a bogus `false` or demanding an uncomputable test.

For a [signature](01_data_model.md#signatures) with a fixed result constraint `R`, a sufficient proof of the result condition covers the completed arguments by a candidate set `P` within the *parameter space*, establishes value production over `P`, and shows that the reported range `S` over `P` satisfies `S ⊆ R` in every reachable return registry state. For a *pure* callable the entry state suffices. An inconclusive range leaves room for other evidence.

For a dependent declaration, an established normal candidate return is a counterexample if the signature's result computation diverges, **panics**, encounters an **error**, completes without a set, or yields a set that excludes the value. Candidate invocation divergence and **panic** supply no normal return to check. Calling a callable already established to belong to a signature uses the callable's ordinary checks. The signature supplies its result guarantee without a separate runtime evaluation of the signature's result computation.

### Minimum Dynamic proofs

For any pair drawn from `int`, built-in integer ranges and enumerated sets of integers, Dynamic Chirp MUST decide internal inclusion, proper inclusion and coextensiveness independently of the optional proof budget. One-sided and empty ranges are included. These proofs compose with the inclusion rules for sequence shapes and homogeneous sequence sets.

For a lambda and signature with no whole-record parameter predicates, Dynamic Chirp MUST recognize argument admission when the lambda provides every signature parameter, defaults every extra parameter, has compatible positional order, and the minimum rules establish inclusion of each signature field constraint in the corresponding lambda field constraint. A declared lambda result constraint suffices when the minimum rules establish its inclusion in the signature result constraint in every reachable return registry state. Ordinary registry stability requirements apply.

Once argument admission and value production are established, Dynamic Chirp MUST recognize the same declared dependent computation on identical projected inputs and direct references to the same supplied nature parameter. Distinct dependent expressions, and comparisons of fixed with dependent declarations, require a sound pointwise proof. The finite nature-projection bound can establish inclusion in a fixed result. A common union of results from different inputs cannot establish their individual correlations.

### Checked promises

When a direct call to the bootstrap `_promise` on a positive belonging expression `v ∈ S` completes normally, Dynamic Chirp MUST retain the successful test as evidence for binding initialization, assignment and supplied argument validation in the enclosing block and its nested blocks within the same activation. Parentheses around the test preserve this rule. Operands are evaluated once in ordinary order. Both the candidate and set must be the same values at validation, and the registry state must be unchanged. Evaluate the initializer, assignment or arguments before applying the evidence.

Validation MUST accept applicable evidence for the current-state test. Persistent commitments still require registry stability, and argument placement, defaults and whole-record predicates undergo their ordinary checks. A bare Boolean carries no required belonging evidence. Explicit tests execute when reached.

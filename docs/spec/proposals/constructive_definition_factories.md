STATUS: Draft

# Proposal: Constructive Definition Factories and Origin Tokens

> [!Note]
> This proposal is informational as a standalone design document; its sections are written in normative specification style to show how they integrate into Chapters 1–5 and `00_fundamental.chirp` once adopted.
>
> **Summary of approach:**
> - **Origin tokens (`_origin` and `_mint_origin`, Layer 1, 2 & 4):** Introduces an opaque, unforgeable built-in *origin nature* (`_origin`) whose *values* serve as deduplication tokens for nominal definitions. Syntactic definition sites supply a stable, unique `_origin`; staging code can mint fresh tokens via `_mint_origin()`.
> - **Uniform `_make_*` factories (Layer 1, 2 & 4):** Adds `_make_shape`, `_make_struct`, and `_make_enum` alongside the existing `_make_trait`, `_make_signature`, and `_make_procedure_signature`. Nominal factories (`_make_struct`, `_make_enum`, `_make_trait`) are nominal (generative) by default when `origin` is omitted, and *pure* / deduplicated by `(origin, components)` when an explicit `origin` token is supplied.
> - **Label values for `_make_enum` and dynamic identifiers (Layer 1, 3 & 4):** Builds on `.L` label sets from [label_sets_and_match.md](label_sets_and_match.md) by exposing their built-in *nature* as `_label`, enabling `_make_enum({ .red, .green })` over any finite *set* of labels.
> - **Surface syntax desugaring (Layer 3):** Unifies `shape { ... }`, `struct { ... }`, `enum { ... }`, `sig(...)`, and `trait(Self) { ... }` as direct sugar over their intrinsic factory operations (without binding lookup, so bootstrap works before names are bound), with each nominal form populating `origin` with its stable definition-site token.

---

## 1. Data model impact ([01_data_model.md](../01_data_model.md))

### Built-in *origin nature* (`_origin`)

Add *Origins* to [Core natures](../01_data_model.md#core-natures):

- Its *values* are opaque, unforgeable *origin* tokens identifying either a syntactic definition site or a distinct minting event.
- Two *origins* are the *same* if and only if they identify the same syntactic definition site or the same minting event. Distinct syntactic definition sites and distinct minting events yield *origins* that are never the *same*.
- *Sameness* on *origins* is *pure*, always terminates, and never depends on the *trait registry*.
- *Origins* have no surface literal syntax and are created only as implicit definition-site tokens or via `_mint_origin`.

### Relationship to *sameness by origin and components*

- *Struct-definitions*, *enum-definitions*, and *traits* each carry an *origin* (a *value* of the *origin nature*) as their origin component under [Sameness by origin and components](../01_data_model.md#sameness-by-origin-and-components).
- As already required by [Natures](../01_data_model.md#natures), distinct kinds of *natures* (such as *struct-definitions* and *enum-definitions*) remain disjoint even when constructed with the *same* *origin* token. Likewise, *traits* have the *trait nature* and are never the *same* as any *nature*.

### Label nature (`_label`)

Assuming *label sets* (`.L`) from [label_sets_and_match.md](label_sets_and_match.md), expose their built-in *nature* as `_label`. Each *value* of `_label` carries a lexical identifier `L`, *implements* the *set trait*, and compares equal under *sameness* if and only if the two labels have the same identifier spelling.

---

## 2. Execution model additions ([02_exec_model.md](../02_exec_model.md))

### Minting origins (`_mint_origin`)

Evaluating `_mint_origin()`:

- Takes no arguments (`param_space` is `shape {}`, `param_defaults` is `{}`).
- Yields a fresh *value* of `_origin` distinct from every previously existing or future *origin*.
- Produces a generative *side-effect* on the execution environment. `_mint_origin` is NOT *pure* and MUST NOT be called in any context requiring *purity* (such as a *predicate* or a *trait*'s *interface factory*).

### Intrinsic factory operations

The execution model provides the following intrinsic definition-factory operations. Each nominal factory accepts an optional `origin` deduplication token whose default is a distinguished internal *fresh-origin sentinel* (distinct from every `_origin` *value*); `_make_shape` likewise uses a distinguished internal *absent-invariant sentinel* (distinct from every *callable*) as the default for its optional `invariant` parameter.

#### `_make_shape(fields, invariant = <absent>)`

- `fields` MUST be a *record*. Every field *value* in `fields` MUST be a *set*.
- If `invariant` is not the absent sentinel:
  - Let `base_shape` be the *shape* with `fields` and no *whole-record predicate*.
  - `invariant` MUST be a *predicate* whose *parameter space* is the *same* *shape* as `base_shape` (see [Shapes](../01_data_model.md#shapes)).
- Yields the *shape* (of *nature* `_shape`) with the declared fields and *constraints* of `fields`, and with `invariant` as its *whole-record predicate* when supplied (or no *whole-record predicate* when omitted).
- *Pure* (may perform *pure* registry reads when establishing that `invariant` is a *predicate*).

#### `_make_struct(shape, defaults = _empty_record, origin = <fresh>)`

- `shape` MUST have intrinsic *nature* `_shape`.
- `defaults` MUST be a *record*.
  - Every key in `defaults` MUST name a declared field of `shape`.
  - Every *value* in `defaults` MUST *belong* to its corresponding field's *constraint* in `shape`, establishing [registry stability](../02_exec_model.md#registry-stability-of-constraints) when the *trait registry* is open.
- Origin resolution:
  - If `origin` is the fresh sentinel, mint a fresh `_origin` (producing a generative *side-effect*, so this invocation is NOT *pure*).
  - Otherwise, `origin` MUST have intrinsic *nature* `_origin`; use `origin` directly (no *side-effect*; *pure* with respect to origin creation).
- Yields the *struct-definition* (of *nature* `_nature`, *belonging* to `_struct_nature`) with `(origin, shape, defaults)`.

#### `_make_enum(symbols, origin = <fresh>)`

- `symbols` MUST be a *set* that is established finite and enumerable (`_is_finite(symbols)` and `_is_enumerable(symbols)` both hold), whose elements all *belong* to `_label` (`symbols ⊆ _label`), and whose extension is registry-stable when the *trait registry* is open.
- Origin resolution follows the exact same rule as `_make_struct` above: omitting `origin` mints a fresh `_origin` (impure generative *side-effect*); supplying `origin ∈ _origin` uses it directly (*pure*).
- Yields the *enum-definition* (of *nature* `_nature`) with `(origin, symbols)`. When `symbols` is *coextensive* with `{}`, yields an empty *enum-definition* with no *values*.

#### `_make_trait(factory, origin = <fresh>)`

- `factory` MUST be a *pure* *value producer* whose *parameter space* is a one-field *shape* accepting every *nature* with no *whole-record predicate* (matching [Traits](../01_data_model.md#traits)).
- Origin resolution follows the exact same rule as `_make_struct` above: omitting `origin` mints a fresh `_origin` (impure generative *side-effect*); supplying `origin ∈ _origin` uses it directly (*pure*).
- Yields the *trait* (of *nature* `_trait`) with `(origin, factory)`.

> [!Note]
> - Because `fields`, `shape`, `symbols`, and `factory` are each the **sole non-default parameter** of their respective factory, [Single-argument calls](../03_core_language.md#single-argument-calls) work uniformly for every factory: `_make_shape({ x = int })`, `_make_struct(S)`, `_make_enum({ .red, .green })`, and `_make_trait(fn(Self: _nature) => ...)`.
> - Omitting `origin` preserves full backward compatibility with existing `_make_trait(fn(Self: _nature) => ...)` calls in `00_fundamental.chirp` and user staging code, while making direct factory calls nominal by default.
> - Supplying a previously minted `origin` (captured by value in a helper) makes a parameterized factory helper *pure* and deduplicating, allowing it to be used inside *predicates* and *trait* *interface factories*.

---

## 3. Core language desugaring ([03_core_language.md](../03_core_language.md))

This proposal introduces **no new syntax or grammar productions**. Instead, the core definition forms lower directly to the intrinsic factory operations above **without performing any binding lookup** (so they continue to operate during bootstrap before `00_fundamental.chirp` exposes the `_make_*` bindings).

### `shape { k1: C1, ..., kn: Cn [| pred] }`

1. Field identifiers `k1`, ..., `kn` MUST be pairwise distinct.
2. Evaluate `C1`, ..., `Cn` once in declaration order in the surrounding scope. Each MUST yield a *set*. Field identifiers introduce no bindings in the surrounding scope.
3. If `| pred` is present, form the *computation* `P` with parameter space `_make_shape(fields={ k1 = C1, ..., kn = Cn })`, no defaults, body `pred`, stable definition-site origin at the `shape` expression, and free outer bindings captured by value.
4. Invoke the intrinsic `_make_shape` operation with `fields = { k1 = C1, ..., kn = Cn }` and `invariant = P` (or the absent sentinel if `| pred` is omitted).

### `struct { k1: C1 [= d1], ..., kn: Cn [= dn] [| pred] }`

Each syntactic `struct` expression has a unique, stable definition-site token `O_site ∈ _origin`.

1. Slot identifiers `k1`, ..., `kn` MUST be pairwise distinct.
2. Evaluate `C1`, ..., `Cn` once in declaration order in the surrounding scope. Each MUST yield a *set*. Slot identifiers introduce no bindings in the surrounding scope.
3. Evaluate each present default expression `di` once in declaration order in the surrounding scope (after all `Ci` have been evaluated).
4. Form the underlying *shape* `H` via the intrinsic `_make_shape` operation over `{ k1 = C1, ..., kn = Cn }` and the optional `| pred` (formed as in `shape` above).
5. Form the defaults *record* `D` mapping each defaulted slot identifier `ki` to its evaluated default `di`.
6. Invoke the intrinsic `_make_struct` operation with `(shape = H, defaults = D, origin = O_site)`.

> [!Note]
> Evaluating all slot *constraints* in declaration order before all slot defaults keeps `struct { ... }` evaluation order strictly consistent with lowering to `_make_shape` followed by `_make_struct`.

### `enum { s1, ..., sn }`

Each syntactic `enum` expression has a unique, stable definition-site token `O_site ∈ _origin`.

1. Symbol identifiers `s1`, ..., `sn` MUST be pairwise distinct.
2. Invoke the intrinsic `_make_enum` operation with `(symbols = { .s1, ..., .sn }, origin = O_site)`.

### `trait(Self) { slots [| pred] }` ([trait_syntax_and_lookup.md](trait_syntax_and_lookup.md))

Each syntactic `trait(Self) { ... }` expression has a unique, stable definition-site token `O_trait ∈ _origin` (and its desugared inner `struct { ... }` carries its own unique, stable site token `O_struct ∈ _origin`).

1. Form the *interface factory* `F = fn(Self: _nature) => struct { slots [| pred] }` (using the intrinsic `_nature` without name lookup, and with `O_struct` as the inner `struct`'s site origin).
2. Invoke the intrinsic `_make_trait` operation with `(factory = F, origin = O_trait)`.

### `sig(params [| pred] [-> R])`

Already lowers without binding lookup to the intrinsic `_make_shape` operation followed by `_make_signature` (when `-> R` is present) or `_make_procedure_signature` (when omitted).

---

## 4. Bootstrap additions ([04_bootstrapped_environment.md](../04_bootstrapped_environment.md), [00_fundamental.chirp](../../../lib/chirp/boot/00_fundamental.chirp))

Expose the following bindings in `00_fundamental.chirp`:

```chirp
// Origins
let pub final _origin = _import(key="natures.origin", format="__chirp_boot");
let pub _mint_origin  = _import(key="origins.mint", format="__chirp_boot");

// Labels (from label_sets_and_match.md)
let pub final _label  = _nature_of(.a);

// Constructive definition factories
let pub _make_shape   = _import(key="shapes.make", format="__chirp_boot");
let pub _make_struct  = _import(key="natures.make_struct", format="__chirp_boot");
let pub _make_enum    = _import(key="natures.make_enum", format="__chirp_boot");
// Existing `_make_trait` ("traits.make") is updated to accept optional `origin`.
```

---

## 5. Static analysis additions ([05_static_analysis.md](../05_static_analysis.md))

- **Purity of explicit-origin calls:** Static Chirp MUST recognize that an invocation of `_make_struct`, `_make_enum`, or `_make_trait` whose `origin` argument is established to *belong* to `_origin` performs no *side-effect* and is deterministic (pure), allowing it inside *predicates*, *trait* *interface factories*, and other *pure* *computations*. Conversely, an invocation where `origin` is omitted (or may be the fresh sentinel) MUST be treated as impure (generative).
- **Known-component specialization:** When the arguments to `_make_shape`, `_make_struct`, `_make_enum`, or `_make_trait` are statically known (including a statically known `origin`), Static Chirp can evaluate or track the resulting *shape*, *struct-definition*, *enum-definition*, or *trait* directly, giving the same precision as surface `shape` / `struct` / `enum` / `trait` literals.
- **Origin distinctness:** Two distinct syntactic definition sites or distinct `_mint_origin()` calls are statically established to yield non-*same* `_origin` *values*, preserving nominal disjointness proofs across both surface syntax and programmatic factory calls.

---

## 6. Worked examples

> [!Note]
> All examples below are informational.

```chirp
// 1. Nominal by default (fresh origin per call, staging-time):
let ColorA = _make_enum({ .red, .green, .blue });
let ColorB = _make_enum({ .red, .green, .blue });
ColorA == ColorB; // false

// 2. Enum composition via set algebra on labels:
let Primary   = { .red, .green, .blue };
let Extended  = _make_enum(Primary ∪ { .alpha });
Extended.alpha ∈ Extended; // true

// 3. Constructing a shape and struct programmatically:
let PointShape = _make_shape(
    fields = { x = int, y = int },
    invariant = fn(x: int, y: int) => x >= 0 && y >= 0,
);
let Point = _make_struct(shape=PointShape, defaults={ x = 0, y = 0 });
let p = Point({ x = 3 }); // { x = 3, y = 0 }

// 4. Pure, deduplicating parameterized factory using a minted origin token:
let vec2_origin = _mint_origin();
let Vec2(T: _nature) => _make_struct(
    shape = _make_shape({ x = T, y = T }),
    origin = vec2_origin,
);

Vec2(int) == Vec2(int);   // true  (same origin, same components)
Vec2(int) == Vec2(char);  // false (same origin, different components)
_is_pure(Vec2);           // true  (origin is supplied, no minting inside Vec2)

// 5. Equivalent surface syntax desugaring:
// `let Vec2Sugar(T: _nature) => struct { x: T, y: T };`
// lowers directly to the same pattern with a compiler-supplied site origin.
```

---

## 7. Open questions

> [!Note]
> This section tracks design questions to resolve before advancing this proposal past `Draft`.

1. **Dynamic record / shape construction and label reflection:**
   `_make_shape` accepts a `_record` for `fields`, which is concise when field names are known statically (`{ x = int, y = int }`). Supporting fully dynamic staging metaprogramming (e.g., `Pick(S, fields)`, `Omit(S, fields)`, merging two shapes, or generating structs from external schemas) will also want:
   - Dynamic record construction from `(label, value)` pairs and dynamic field projection by `_label`.
   - Reflection queries over existing definitions (e.g., `_fields_of(S)` returning a `_record` of field constraints or set of `_label`s, `_symbols_of(E)` returning a finite set of `_label`s, `_shape_of(S)`, `_defaults_of(S)`).
   - A `string <-> _label` conversion bridge (e.g., `_label_from_string` / `_label_name`) for computing new identifiers during staging.
   These can be specified as a follow-up reflection/staging proposal once this foundation lands.
2. **Constructive computation factory for dynamic invariants:**
   When a *shape*'s fields are computed dynamically, a caller cannot currently write a lambda literal whose *parameter space* matches that dynamic *shape* to pass as `invariant`. A future constructive factory for *computations* will close that gap without changing `_make_shape`'s contract.
3. **Unifying `_make_signature` and `_make_procedure_signature`:**
   With an absent-argument sentinel already used for `_make_shape`'s `invariant`, `_make_signature(input: _shape, result = <absent>)` could optionally subsume `_make_procedure_signature`, or the two can remain separate for clarity and backward compatibility.
4. **Visibility of the absent/fresh sentinel:**
   Should the default sentinel(s) for omitted `origin` and `invariant` remain private to the bootstrap factories (only observable via `param_defaults`), or should Chirp expose a general-purpose `_none` / `_absent` sentinel?
5. **Interaction with `rec { ... }` ([recursion.md](recursion.md)):**
   Confirm that `rec { ... }` continues to recognize syntactic `struct { ... }` entries directly (since `rec` ties knot identities before evaluating entry descriptors), while non-recursive calls to `_make_struct` inside `rec` bodies behave as ordinary expressions.

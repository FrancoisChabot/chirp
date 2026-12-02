# Nothing, the optionality mechanism

Status — READY.

Provide a standard singleton absence *value* `nothing` and a flat optionality helper `optional(T)` in the standard library (`std/optional`), built directly on `_mint_finite(1)` and set union:

```chirp
// std/optional.chirp
let minted = _mint_finite(1);
let pub final nothing_nature = minted.nature;
let pub final nothing = minted.values[0];

let pub optional(pos T: _Set): _Set => T ∪ {nothing};
```

Because Chirp models *constraints* as *sets* with flow-sensitive refinement, flat optionality requires no wrapper *nature*, no unwrapping syntax, and no interpreter or bootstrap privileges. And because `_import("std/optional")` shares one initialization per canonical path ([Modules and the initial environment](../../spec/03_core_language.md#modules-and-the-initial-environment)), all standard library modules (such as `std/json`) and user modules share the exact same `nothing` *value*.

## Usage and refinement

A *value* of *constraint* `T` already *belongs* to `optional(T)` without wrapping, and checking `!= nothing` (or matching `{nothing}` / `==nothing`) narrows the *constraint* back to `T \ {nothing}`:

```chirp
let { nothing, optional } = _import("std/optional");

let find_port(pos cfg: has { port: optional(int) }): int {
    let p = cfg.port;
    if (p != nothing) {
        p        // refined to int (since nothing ∉ int)
    } else {
        8080
    }
}

let label = match (cfg.port) {
    ==nothing => "default",
    int => "explicit",
};
```

### JSON interoperability

Once Chirp also has real numbers, JSON values can parse directly into native Chirp values (`null` -> `nothing`, booleans -> `bool`, numbers -> `int`/real, strings -> `string`, arrays -> `_seq`, objects -> `_record`). Consumers can then validate decoded payloads with ordinary *shapes*:

```chirp
let { optional } = _import("std/optional");
let json = _import("std/json");

let user_shape = has {
    name: string,
    age: int,
    nickname: optional(string),
};

let raw = json.parse(data);
if (raw ∈ user_shape) {
    // raw.name ∈ string, raw.age ∈ int, raw.nickname ∈ optional(string)
}
```

Note that `has { ... }` distinguishes a key mapped to `null` from a missing key:

- `{"name": "Alice", "age": 30, "nickname": null}` *belongs* to `user_shape` (`nickname` is present with *value* `nothing`).
- `{"name": "Alice", "age": 30}` does **not** *belong* to `user_shape` (`nickname` is absent from the *record*).

## Semantics

- **Intrinsic *nature***: `nothing` is the sole *value* of `nothing_nature`, a 1-element minted *nature* created via `_mint_finite(1)`. It is disjoint from every other *nature* (`_record`, `bool`, `int`, enums, structs, etc.).
- **Not a *set***: `nothing` is a plain *value*, not a *set* (`nothing ∈ _Set` is `false`). Use `{nothing}`, `==nothing`, or `nothing_nature` when a singleton *set* is needed.
- **Sameness and enumeration**: `nothing == nothing` is `true`, and `nothing == v` is `false` for every other *value* `v`. Both `{nothing}` and `nothing_nature` are finite-enumerable, yielding `nothing` once.
- **No other built-in traits**: `nothing_nature` does not implement `_Orderable`, `_Callable`, `_Dereferenceable`, `_Indexable`, or arithmetic traits. Module authority prevents external modules from registering foreign traits on it.
- **Idempotence of `optional`**: `optional(T)` accepts any *set* `T` (it does not test `nothing ∈ T`, which could diverge for arbitrary predicate sets).

## Tradeoff: flat optionality does not nest

Because set union is idempotent, `optional(optional(T))` is *coextensive* with `optional(T)`, and `optional(_any)` is *coextensive* with `_any`.

- `optional(T)` cannot distinguish "absent" from "present with *value* `nothing`" when `T` may itself contain `nothing` (for example, a generic `map.get(key)` over values of *constraint* `_any` or `optional(V)`).
- Core Chirp protocols already avoid this where needed (for example, `_Dereferenceable` / `_Cursor` uses `can_deref` + `deref` rather than a sentinel return value).
- When a generic API genuinely needs nestable optionality over arbitrary `T` (including `_any`), it should use a tagged *struct* (such as `struct { pos value: T }` unioned with `{nothing}`) or a private `_mint_finite(1)` sentinel rather than bare `optional(T)`. Keeping this in `std/optional` also makes it easy to add a tagged wrapper alongside `optional` later if needed.

## Placement

`nothing`, `nothing_nature`, and `optional` live in `std/optional` for v0.2 rather than the bootstrapped environment, keeping bootstrap minimal and avoiding burning global names before broader real-world use. Promotion to bootstrap can be reconsidered later if importing `std/optional` proves pervasive or if bootstrap APIs (such as `_describe_range`, which currently uses `_empty_record` for absent endpoints in [Range and nature inspection](../../spec/04_bootstrapped_environment.md#range-and-nature-inspection)) adopt `nothing`.

STATUS: Draft

# Proposal: Permanent Trait Exclusion

> [!Note]
> This proposal is informational as a standalone design document. The rules below are written for integration into the execution model (`02_exec_model.md`) and bootstrap (`04_bootstrapped_environment.md` and `lib/chirp/boot/00_fundamental.chirp`). It introduces no new syntax, no grammar changes, and no changes to *nature* *sameness*. [Scalar singleton shorthand](scalar_singleton_sets.md#adoption-dependencies) depends on the built-in exclusions specified here.

## Motivation

A module can define a password *nature* and permanently exclude the `Printable` *trait* for it during staging. Every module then observes the same permanent absence of that *implementation*, even while other *natures* can still implement `Printable`.

Recording exclusions constructively in the *trait registry*—parallel to `_implement` and `_seal_trait`—works uniformly for every *nature* (including `struct`, `enum`, `_mint_finite`, built-in *natures*, and imported *natures*) without adding surface syntax or coupling *sameness* to the *trait registry*.

## Trait registry exclusions

Alongside the open or sealed status of each *trait* and registered `(trait, nature)` *implementations*, the *trait registry* records excluded `(trait, nature)` pairs for the execution environment.

- Excluding a `(trait, nature)` pair is a *side-effect* on the execution environment. It never alters any existing *value*, its *nature*, or its *sameness*.
- Exclusion is monotonic and permanent:
  - Once a `(trait, nature)` pair is excluded, that exclusion cannot be removed or replaced by an *implementation*.
  - Excluding a `(trait, nature)` pair that already has an *implementation*—including any intrinsic or built-in *implementation* (such as the intrinsic *sameness trait*, or built-in *implementations* of `_Set` and `_Callable`)—is an **error**.
  - Re-excluding an already-excluded `(trait, nature)` pair is a no-op.
  - Excluding an unimplemented `(trait, nature)` pair whose *trait* is already sealed (including in a frozen registry) is a no-op, because absence is already permanent.
- A *permitted extension* of a registry state is any state reachable by zero or more valid registrations, exclusions, sealings, or a freeze.

## Bootstrap intrinsic

The standard bootstrap exposes an exclusion intrinsic alongside `_implement` and `_seal_trait`:

```chirp
// Permanently excludes a trait for a given nature in the staging environment.
let pub _exclude = _import(key="traits.exclude", format="__chirp_boot");
```

- `_exclude` has *parameter space* `shape { trait: _trait, on: _nature }` and no *parameter defaults*.
- On valid arguments, calling `_exclude(trait=T, on=N)` records the exclusion of `(T, N)` in the current *trait registry* under the rules above and completes normally without yielding a *value*.

```chirp
let Printable = _make_trait(fn(Self: _nature) => struct {
    render: sig(value: Self -> string),
});

let Password = struct { secret: string };
_exclude(trait=Printable, on=Password);

let password = Password({secret="example"});

_implements(trait=Printable, on=Password); // false
let hidden: ~Printable = password;         // valid with Printable still open
```

> [!Note]
> Because `_exclude` mutates the *trait registry*, it is a staging operation just like `_implement`. Parameterized *nature* factories remain *pure*; excluding a *trait* for a parameterized *nature* is performed as a staging step alongside any parameterized `_implement` calls.

## Registration and registry stability

- Registering an *implementation* of an excluded `(trait, nature)` pair is an **error**. This applies to every registration path, including `_implement` and bootstrap registration. Once `_implement` has received valid *trait* and *nature* arguments, it checks the exclusion before any interface resolution it initiates. If [trait syntax](trait_syntax_and_lookup.md) is adopted, `impl T for N` checks the exclusion after evaluating `T` and `N` and before resolving the interface or evaluating the entries.
- `_implements` yields `false` for an excluded pair, and every *value* of that *nature* fails the corresponding trait belonging test. Explicit [interface resolution](../02_exec_model.md#interface-resolution) remains available under the ordinary rules. An interface describes the required operations for the pair.
- A failed *implementation* lookup for an excluded pair establishes permanent absence in every [permitted registry extension](../02_exec_model.md#registration). It can discharge a [registry stability](../02_exec_model.md#registry-stability-of-constraints) check even while the *trait* is open. The absence applies to the specific pair. An open lookup for another *nature* still follows the ordinary rules.

## Built-in scalar exclusions

Before bootstrap starts, the initial *trait registry* excludes the intrinsic *set trait* for the intrinsic integer, character, string, and Boolean *natures*. These exclusions refer to the intrinsic identities that bootstrap exposes as `int`, `char`, `string`, `bool`, and `_Set`.

> [!Note]
> Existing programs that register `_Set` implementations for these four *natures* encounter an **error** at registration after adoption. The scalar singleton shorthand relies on this guarantee when rewriting literal operands to enumerated sets.

STATUS: Draft

# Proposal: Parameter-Dependent Result Constraints

> [!Note]
> This is a placeholder proposal recording an open specification gap. The scoping, signature, and static-analysis rules remain open.

## Problem

Under [Forming and invoking a result-constrained lambda](../spec/02_exec_model.md#forming-and-invoking-a-result-constrained-lambda) and [Lambdas, calls, and signatures](../spec/03_core_language.md#lambdas-calls-and-signatures), both inline lambda result *constraints* (`fn(params): R`) and *signature* result *constraints* (`fn((params) -> R)`) evaluate `R` once in the surrounding scope, with parameter identifiers explicitly out of scope inside `R`.

Consequently, polymorphic *callables* cannot express return *constraints* that depend on a parameter *value* (such as a passed *nature* or *set*):

- `let keep(T: _nature, x | x ∈ T) => x;` cannot declare `: T` as its result *constraint*.
- A generic factory or identity *signature* like `fn((T: _nature, x: T) -> T)` or `fn((it: Iter) -> @it)` cannot be written directly.
- Currently, callers of polymorphic functions must rely entirely on the analyzer's unannotated *result_space* or lose the correlation between input and output *constraints* across higher-order *signatures*.

## Goals

- Allow result *constraints* in lambdas, named functions, and *signatures* to reference declared parameter identifiers when needed, while preserving existing fixed-result behavior when no parameter is referenced.
- Integrate cleanly with *callable* `result_space`, *signature* belonging, and *signature* *sameness*.

## Proposed direction

- **Computations carry a *signature* as a component:** Unify the declared interface of a *computation* (`input_shape`, `param_order`, and optional `result_constraint`) into a single *signature* component stored on every *computation* (using a procedure *signature* when `: R` is omitted), kept alongside `param_defaults` and distinct from the analyzer's inferred `result_space`.
- **Single dependent-result mechanism:** Extending *signatures* to allow a parameter-dependent `-> R` automatically extends lambdas, named functions, and *recursive groups* (`mutual { ... }`): Phase 1 forms each `_lambda` knot's *signature* without executing its body, and Phase 3's `base_sig` is the *computation*'s own *signature*.

## Open questions

- **Evaluation timing and *purity*:** When a result *constraint* `R` references parameters, `R` must be evaluated per *invocation* (after argument completion and before or after body execution). Must dependent result expressions be *pure* (and registry-stable), and what happens if evaluating `R` itself diverges or **panics**?
- **Interaction with `result_space`:** For a *signature* `fn((T: _nature, x: T) -> T)` or a dependent lambda, how does `result_space(P)` over an argument *subset* `P` relate to evaluating `R` over `P` (e.g., unioning or computing a conservative *value-range* over `P`)?
- **Representation and *sameness* of *signatures*:** If *signatures* support parameter-dependent `-> R`, `R` can no longer be a single pre-evaluated *set* *value*—it becomes a *computation* over the *input shape* (analogous to a *shape*'s *whole-record predicate*). How does that affect `_make_signature` (which also accepts `order: _seq_of(_label) = []` under [Explicit Positional Arguments](explicit_positional_arguments.md#static-checking-and-constructive-apis)), *signature* *sameness* (by origin and components vs. fixed *set*), and compatibility with non-dependent *signatures*?
- **Defaulted parameters in `mutual { ... }` `req_sig`:** When a `_lambda` knot has both defaults and a dependent `: R` that references a defaulted parameter `x`, should Phase 3's synthesized `req_sig` substitute `x`'s default into `R`, or only omit defaulted parameters that `R` does not reference?
- **Static Chirp checking:** What proof obligations apply when verifying a dependent result *constraint* in Static Chirp, especially when `R` depends on a *nature* or *set* parameter `T`?

## Dependencies

- **Upstream:**
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — signatures, lambdas, and `_make_signature` gain `pos` / `order`, which dependent result constraints must compose with.
  - [Dynamic Runtime Proofs](dynamic_runtime_proofs.md) — establishes the baseline signature-belonging proof floor that dependent result constraints must extend.
  - [Unified Single-Nature Sequences](unified_sequences.md) — optional target for tighter return constraints on generic sequence helpers (e.g., `empty` or `push`).
- **Downstream:**
  - [Value-Dispatched Trait Invocation](value_dispatched_trait_invocation.md) — optional enabler for tight Static Chirp return constraints when dispatching trait methods returning `Self` on trait-constrained values.
  - [Enumerable Protocol and `for` Loops](enumerable_and_for_loops.md) — optional enabler for expressing element/iterator return constraints in `_Enumerable` helpers.
  - [Range and Built-In Set Introspection](set_and_range_introspection.md) — optional enabler for generic range/set introspection signatures.

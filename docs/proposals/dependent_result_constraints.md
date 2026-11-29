STATUS: Draft

# Proposal: Parameter-Dependent Result Constraints

> [!Note]
> This draft establishes the proposed direction for parameter-dependent result constraints. The remaining bounding, proof-floor, and Static Chirp open questions are listed below.

## Problem

Under [Forming and invoking a result-constrained lambda](../spec/02_exec_model.md#forming-and-invoking-a-result-constrained-lambda) and [Lambdas, calls, and signatures](../spec/03_core_language.md#lambdas-calls-and-signatures), both inline lambda result *constraints* (`fn(params): R`) and *signature* result *constraints* (`fn((params) -> R)`) evaluate `R` once in the surrounding scope, with parameter identifiers explicitly out of scope inside `R`.

Consequently, polymorphic *callables* cannot express return *constraints* that depend on a parameter *value* (such as a passed *nature* or *set*):

- `let keep(T: _nature, x | x ∈ T) => x;` cannot declare `: T` as its result *constraint*.
- A generic factory or identity *signature* like `fn((T: _nature, x | x ∈ T) -> T)` or `fn((it: Iter) -> @it)` cannot be written directly.
- Currently, callers of polymorphic functions must rely entirely on the analyzer's unannotated *result_space* or lose the correlation between input and output *constraints* across higher-order *signatures*.

## Goals

- Allow result *constraints* in lambdas, named functions, and *signatures* to reference declared parameter identifiers when needed, while preserving existing fixed-result behavior when no parameter is referenced.
- Integrate cleanly with *callable* `result_space`, *signature* belonging, and *signature* *sameness*.

## Proposed direction

- **Scoping and shadowing:** Declared parameter identifiers are unconditionally in scope inside `: R` and `-> R`, shadowing any outer *binding* of the same name (updating [02_exec_model.md](../spec/02_exec_model.md#forming-and-invoking-a-result-constrained-lambda)). If a result *constraint* needs an outer *binding* that shares a parameter's name, rename the inner parameter.
- **Two-case result *constraint* (mirroring *shapes*):** Represent an optional *result constraint* on *signatures* and *computations* as either:
  - **Fixed (`Set`):** When `R` references no declared parameter identifier (under the shadowing rule above), evaluate `R` once at formation time in the surrounding scope and store the resulting *set* *value*. This preserves existing formation behavior ([02_exec_model.md](../spec/02_exec_model.md#forming-and-invoking-a-result-constrained-lambda)), structural *signature* *sameness* (`fn((x: int) -> int) == fn((x: int) -> int)` remains `true`), and `_make_signature(input, result, order=[])` compatibility.
  - **Dependent (`Computation`):** When `R` references one or more declared parameters, form `R` as a *pure* *computation* over the *input shape* that MUST yield a `_Set` on normal completion. *Signature* *sameness* compares dependent `R` by *computation* *sameness* (origin and components), mirroring how *shapes* handle optional *whole-record predicates* ([01_data_model.md](../spec/01_data_model.md#shapes)). A fixed `R` and a dependent `R` are never the *same* *signature* (though they may be *coextensive*).
- **Evaluation timing:** Dependent `R` MUST be *pure* and is evaluated **after** the body completes normally (in `R_return`), testing `yielded_value ∈ R(args)` in `R_return` (matching [02_exec_model.md](../spec/02_exec_model.md#effectful-invocations-and-captures-across-registry-states)). If the body diverges or **panics**, `R` does not run; if `R(args)` diverges, **panics**, or yields a non-`_Set`, that outcome propagates.
- **Computations carry a *signature* as a component:** Unify the declared interface of a *computation* (`input_shape`, `param_order`, and optional `result_constraint`) into a single *signature* component stored on every *computation* (using a procedure *signature* when `: R` is omitted), kept alongside `param_defaults` and distinct from the analyzer's inferred `result_space`.
- **Single dependent-result mechanism:** Extending *signatures* with the fixed/dependent `result_constraint` automatically extends lambdas, named functions, and *recursive groups* (`mutual { ... }`): Phase 1 forms each `_lambda` knot's *signature* without executing its body, Phase 3's `base_sig` is the *computation*'s own *signature*, and when a `_lambda` knot has both defaults and a dependent `: R` referencing defaulted parameters, Phase 3's `req_sig` curries `R` by binding those omitted parameters to their defaults.
- **Constructive API:** Keep `_make_signature(input, result, order=[])` unchanged for fixed `_Set` results, and expose dependent *signature* construction via an additive parameter or constructor (e.g., `result_fn` or `_make_dependent_signature`).

## Open questions

- **`result_space(P)` bounding over non-singleton `P`:** For a singleton argument *set* `{args}`, `R(args)` yields the exact dependent *constraint*; for a general *subset* `P`, specify when implementations MAY approximate with `_any` vs. any minimum bounding rules (e.g., constant-folding or unioning over finite `P`).
- **Dependent *signature* belonging proof floor:** Beyond recognizing identical dependent `R` *computations* (and fixed-vs-fixed inclusion under [Dynamic Runtime Proofs](../spec/02_exec_model.md#minimum-dynamic-proofs)), what minimum proof floor—if any—should Dynamic Chirp require for dependent *signatures*?
- **Static Chirp checking:** What proof obligations apply when verifying a dependent result *constraint* in Static Chirp, especially when `R` depends on a *nature* or *set* parameter `T`?

## Dependencies

- **Upstream:**
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — signatures, lambdas, and `_make_signature` gain `pos` / `order`, which dependent result constraints must compose with.
  - [Dynamic Runtime Proofs](../spec/02_exec_model.md#minimum-dynamic-proofs) — establishes the baseline signature-belonging proof floor that dependent result constraints must extend.
  - [Unified Single-Nature Sequences](unified_sequences.md) — optional target for tighter return constraints on generic sequence helpers (e.g., `empty` or `push`).
- **Downstream:**
  - [Value-Dispatched Trait Invocation](value_dispatched_trait_invocation.md) — optional enabler for tight Static Chirp return constraints when dispatching trait methods returning `Self` on trait-constrained values.
  - [Enumerable Protocol and `for` Loops](enumerable_and_for_loops.md) — optional enabler for expressing element/iterator return constraints in `_Enumerable` helpers.
  - [Range and Built-In Set Introspection](set_and_range_introspection.md) — optional enabler for generic range/set introspection signatures.

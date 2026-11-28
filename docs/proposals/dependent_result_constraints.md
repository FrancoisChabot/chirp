STATUS: Draft

# Proposal: Parameter-Dependent Result Constraints

> [!Note]
> This is a placeholder proposal recording an open specification gap. The scoping, signature, and static-analysis rules remain open.

## Problem

Under [Forming and invoking a result-constrained lambda](../spec/02_exec_model.md#forming-and-invoking-a-result-constrained-lambda) and [Lambdas, calls, and signatures](../spec/03_core_language.md#lambdas-calls-and-signatures), both inline lambda result *constraints* (`fn(params): R`) and *signature* result *constraints* (`sig(params -> R)`) evaluate `R` once in the surrounding scope, with parameter identifiers explicitly out of scope inside `R`.

Consequently, polymorphic *callables* cannot express return *constraints* that depend on a parameter *value* (such as a passed *nature* or *set*):

- `let keep(T: _nature, x | x ∈ T) => x;` cannot declare `: T` as its result *constraint*.
- A generic factory or identity *signature* like `sig(T: _nature, x: T -> T)` or `sig(it: Iter -> @it)` cannot be written directly.
- Currently, callers of polymorphic functions must rely entirely on the analyzer's unannotated *result_space* or lose the correlation between input and output *constraints* across higher-order *signatures*.

## Goals

- Allow result *constraints* in lambdas, named functions, and *signatures* to reference declared parameter identifiers when needed, while preserving existing fixed-result behavior when no parameter is referenced.
- Integrate cleanly with *callable* `result_space`, *signature* belonging, and *signature* *sameness*.

## Open questions

- **Evaluation timing and *purity*:** When a result *constraint* `R` references parameters, `R` must be evaluated per *invocation* (after argument completion and before or after body execution). Must dependent result expressions be *pure* (and registry-stable), and what happens if evaluating `R` itself diverges or **panics**?
- **Interaction with `result_space`:** For a *signature* `sig(T: _nature, x: T -> T)` or a dependent lambda, how does `result_space(P)` over an argument *subset* `P` relate to evaluating `R` over `P` (e.g., unioning or computing a conservative *value-range* over `P`)?
- **Representation and *sameness* of *signatures*:** If *signatures* support parameter-dependent `-> R`, `R` can no longer be a single pre-evaluated *set* *value*—it becomes a *computation* over the *input shape* (analogous to a *shape*'s *whole-record predicate*). How does that affect `_make_signature`, *signature* *sameness* (by origin and components vs. fixed *set*), and compatibility with non-dependent *signatures*?
- **Static Chirp checking:** What proof obligations apply when verifying a dependent result *constraint* in Static Chirp, especially when `R` depends on a *nature* or *set* parameter `T`?

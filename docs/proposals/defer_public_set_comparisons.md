STATUS: Draft

# Proposal to Defer Public Set Comparisons

## Problem

In Dynamic Chirp, testing `x ∈ A` supplies one candidate to `A`. Evaluating `A ⊆ B` asks whether every value that belongs to `A` also belongs to `B`. The current rules return `true` or `false` when the implementation can establish an answer and raise an **error** when it can establish neither. Proper inclusion (`⊂`) and coextensiveness (`_coextensive`) have the same problem. [Set comparisons](../spec/01_data_model.md#comparisons) · [Establishing facts](../spec/02_exec_model.md#establishing-facts)

Comparing two integer ranges can be as simple as comparing their bounds. Replacing one range with a predicate set that describes the same values can leave the comparison undecided. A branch such as `if (A ⊆ B)` can therefore trap even when testing individual values against both sets is straightforward.

## Proposed v0.1 scope

- Omit the public set comparison operators `⊆` and `⊂`, their ASCII spellings `_subseteq` and `_subset`, and the bootstrap binding `_coextensive`.
- Keep inclusion, proper inclusion, and coextensiveness as mathematical relations in the specification. Retain internal proofs wherever the language requires them, including proofs used to establish signature belonging. If adopted, the minimum set comparison rules from the Dynamic Runtime Proofs draft apply to those internal proofs. [Dynamic Runtime Proofs](dynamic_runtime_proofs.md#minimum-runtime-proofs)
- Preserve value belonging (`∈`, `∉`), set composition, and sameness (`==`, `!=`). Sameness continues to use each value's nature and its sameness rules. Signature belonging continues to follow its existing proof and error rules. [Sameness](../spec/01_data_model.md#sameness) · [Establishing facts](../spec/02_exec_model.md#establishing-facts)

On adoption, update the lexical rules, grammar, bootstrap exports, guide, interpreter, and conformance cases for the removed operations. Keep coverage for internal proofs through the language features that rely on them.

## Future public queries

A later public query should distinguish an established `true`, an established `false`, and `unknown` when the implementation can establish neither. For an inclusion query, a counterexample establishes `false`. An inconclusive search returns `unknown`. The API and any minimum proof guarantees can be designed separately.

## Dependencies

- **Upstream:** None.
- **Downstream:**
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — adopting this proposal first avoids migrating `_coextensive`'s positional order only to remove it.
  - [Dynamic Runtime Proofs](dynamic_runtime_proofs.md) — applies its minimum set-comparison proof rules strictly to internal proofs (such as signature belonging) rather than public operators.
  - [Using Checked Promises in Dynamic Validation](dynamic_promise_validation.md) — provides checked callback adapters for predicate-set constraints when public set comparisons are deferred.

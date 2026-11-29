STATUS: Draft

# Proposal: Dynamic Runtime Proofs

> [!Note]
> This draft proposes additions to [Establishing facts](../spec/02_exec_model.md#establishing-facts). The earlier mutable-binding constraint inference section was superseded by [Mandatory Mutable Binding Constraints](mandatory_mutable_binding_constraints.md), which requires every `mut` binding to declare an explicit `: C` constraint.

## Minimum runtime proofs

A conservative Boolean *value-range* of `{true, false}` leaves a proof undecided. Under [Defer Public Set Comparisons](defer_public_set_comparisons.md), `⊆`, `⊂`, and coextensiveness are internal mathematical relations rather than public operators. Extend the existing minimum in [Establishing facts](../spec/02_exec_model.md#establishing-facts) with these cases:

- For internal inclusion (`⊆`), proper inclusion (`⊂`), and coextensiveness proofs, decide comparisons where each operand is `int`, a built-in integer range (including one-sided and empty ranges), or an enumerated set of integers. Use integer bounds and finite entries to decide the relation. Compose with the `_seq` / `has [...]` / `_seq_of` internal inclusion proof floor from [Unified Single-Nature Sequences](unified_sequences.md#homogeneous-sequence-sets-_seq_of) (e.g., `has [C0, …, Ck] ⊆ _seq_of(D)` and `_seq_of(A) ⊆ _seq_of(B)`). The answer is independent of the optional proof budget.
- For signature belonging, recognize a lambda whose parameter names include all of the signature's parameter names (with a default for every extra lambda parameter), no whole-record predicate on either parameter shape, positional order compatible with the signature under [Explicit Positional Arguments](explicit_positional_arguments.md#signature-belonging) (an empty signature order imposes no positional requirement), and parameter constraints that the minimum internal set-comparison rules establish include the corresponding signature constraints. With a result constraint on the signature, an explicit lambda result constraint that the minimum rules establish is a subset of the signature's result constraint suffices if that inclusion holds in every reachable return registry state. For example, `(fn(x: int): int => x) ∈ fn((x: 0..=10) -> int)`, `(fn(pos x: 1..=3): int => x) ∈ fn((pos x: {1, 2, 3}) -> int)`, and `(fn(pos x: int = 0, amount: int = 1): int => x + amount) ∈ fn((pos x: int) -> int)` all yield `true`.

Apply the signature rule only when the proof also discharges argument admission and registry stability under the existing rules. The proof range alone never authorizes skipping execution of a reached test or call.

Implementations MAY establish further answers through sound proofs. If neither answer can be established, evaluation remains an **error**. A query that exposes an undecided result is a separate design question.

## Dependencies

- **Upstream:**
  - [Unified Single-Nature Sequences](unified_sequences.md) — supplies the `_seq` / `has [...]` / `_seq_of` internal inclusion proof floor composed with the set-comparison rules here.
  - [Defer Public Set Comparisons](defer_public_set_comparisons.md) — scopes the minimum set-comparison proof rules here to internal proofs (such as signature belonging) rather than public operators.
  - [Explicit Positional Arguments](explicit_positional_arguments.md) — supplies the `param_order` compatibility check used by the signature-belonging proof floor.
  - [Mandatory Mutable Binding Constraints](mandatory_mutable_binding_constraints.md) — historical (superseded the earlier mutable-binding inference section; not a technical blocker).
- **Downstream:**
  - [Using Checked Promises in Dynamic Validation](dynamic_promise_validation.md) — relies on the signature proof floor here to admit checked callback adapters.
  - [Parameter-Dependent Result Constraints](dependent_result_constraints.md) — must extend the signature-belonging proof floor once result constraints can reference parameters.

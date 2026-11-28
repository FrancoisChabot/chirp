STATUS: Draft

# Proposal: Dynamic Value-Ranges and Runtime Proofs

> [!Note]
> This draft proposes additions to [Bindings and constraints](../spec/02_exec_model.md#bindings-and-constraints), [Establishing facts](../spec/02_exec_model.md#establishing-facts), and [Declarations and scope](../spec/03_core_language.md#declarations-and-scope).

## Inferring a mutable binding's constraint

For `let mut x = expr;`, derive the initializer's *value-range* from the flow-refined constraints at the declaration, before evaluating `expr`. Use that set as the *binding*'s constraint for its entire lifetime. Evaluate `expr` once in a value context and apply the ordinary initialization and [registry stability](../spec/02_exec_model.md#registry-stability-of-constraints) rules to the yielded value. Reassignments use the same binding constraint.

`_value_range(expr)` denotes the inference operation in this draft. It is specification notation. Deriving the range MUST preserve the initializer's prescribed evaluation, including side effects and abrupt outcomes. In particular, deriving a range MUST NOT invoke the initializer or its callees to sample their results.

The inference rules use lexical constraints and facts established by control flow at the declaration. A parameter starts with its declared constraint or `_any` when omitted. Call-site arguments and invocation-specific captured values MUST NOT specialize these constraints. For example, calling a function with `0` for a parameter declared as `int` does not narrow that parameter to `{0}` in the function's body.

### Initial inference rules

- A scalar literal, the bootstrap bindings `true` and `false`, and a symbol projection on a lexically known enum-definition each have the singleton of the corresponding value as their range.
- A reference to a binding uses that binding's constraint as refined at the reference. In the true branch of `if (x == k)`, a comparison against a known scalar constant `k` narrows the range of `x` to `{k}` while the fact holds. Reassignment invalidates facts about the previous value.
- A call to a lexically known lambda with an explicit result constraint uses the result constraint fixed when that lambda was formed, if the set is available without invoking the callee. Use the declared range even if analysis can infer a smaller range from the body. A call through a binding constrained to a single signature with a result constraint uses that result constraint if the signature has no whole-record predicate, the call supplies its exact fields, and the minimum set comparison rules establish that each argument range is a subset of the corresponding field constraint. Resolve a single unnamed argument to the sole field of a single-field signature.
- An `if` with two value branches takes the union of their ranges in source order. Two enumerated ranges combine into one enumerated set. If the condition's range under these rules is `{true}` or `{false}`, use only the corresponding branch's range.
- Use `_any` where the inference rules do not supply a range. Additional analysis MAY derive tighter bounds for diagnostics or optimization. It MUST preserve the inferred binding constraint and the outcomes of checks against it.

During staging, a refinement must still hold where it is used. Discard a refinement if an intervening registry change may invalidate it and the inference rules cannot re-establish it. The inferred range must bound normal results in each reachable return registry state under [Effectful invocations and captures across registry states](../spec/02_exec_model.md#effectful-invocations-and-captures-across-registry-states). Use `_any` when the specified rules cannot supply such a bound.

```chirp
let start(): int => 0;
let mut n = start();       // int
n = 1;                     // succeeds

let copy(x: int) {
    let mut a = x;         // int, including when copy(0) runs
    if (x == 0) {
        let mut b = x;     // {0}
        b = 1;             // error
    }
}
```

## Minimum runtime proofs

The same range and constraint facts can support runtime proofs. A conservative Boolean range of `{true, false}` leaves the answer undecided. Extend the existing minimum in [Establishing facts](../spec/02_exec_model.md#establishing-facts) with these cases:

- For `⊆`, `⊂`, and coextensiveness, decide comparisons where each operand is `int`, a built-in integer range (including one-sided and empty ranges), or an enumerated set of integers. Use integer bounds and finite entries to decide the relation. The answer is independent of the optional proof budget. For example, `_coextensive(left={1, 2, 3}, right=1..=3)` yields `true`.
- For signature belonging, recognize a lambda with the same parameter names, no whole-record predicate on either parameter shape, and parameter constraints that the minimum set comparison rules establish include the corresponding signature constraints. The single-field call rule is satisfied by the matching field names. With a result constraint on the signature, an explicit lambda result constraint that the minimum rules establish is a subset of the signature's result constraint suffices if that inclusion holds in every reachable return registry state. For example, `(fn(x: int): int => x) ∈ sig(x: 0..=10 -> int)` yields `true`.

Apply the signature rule only when the proof also discharges argument admission and registry stability under the existing rules. The proof range alone never authorizes skipping execution of a reached test or call.

Implementations MAY establish further answers through sound proofs. If neither answer can be established, evaluation remains an **error**. A query that exposes an undecided result is a separate design question.

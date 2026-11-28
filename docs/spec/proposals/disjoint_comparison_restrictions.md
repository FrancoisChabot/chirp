STATUS: Draft

# Proposal: Diagnostics for Disjoint Natures

> [!Note]
> This draft supersedes the binary *sameness* comparison rule previously sketched in the [label-set proposal](label_sets_and_match.md).

## 1. Scope

Dynamic and Static Chirp MAY warn when the possible *natures* at a binary *sameness* comparison (`==` or `!=`) or a *belonging* test (`∈` or `∉`, also written `_in` or `_notin`) are provably disjoint. A warning leaves program validity, evaluation, and results governed by the ordinary rules for the operator.

Across distinct *natures*, `==` yields `false` and `!=` yields `true` after both operands yield values. The right operand of `∈` or `∉` still MUST yield a *set*. Ordering comparisons retain their existing requirements. The diagnostic applies only to the four listed binary operators.

## 2. Establishing disjointness

Use the flow-refined *constraints* applicable when each operand is evaluated. The analysis may use parameter declarations, local binding *constraints*, lexical facts about outer bindings, and control-flow refinement. Reassignment is handled by the general refinement rules, including left-to-right operand evaluation: if evaluating the left operand may reassign a *binding* read by the right operand, any invalidated refinement no longer applies to the right operand. When an assignment may invalidate a refinement and the analysis lacks a sound updated bound, it may fall back to the binding's declared *constraint*. See [bindings and constraints](../02_exec_model.md#bindings-and-constraints). The diagnostic applies to reachable sites where neither operand is established to have an empty *value-range*.

- For `lhs == rhs` and `lhs != rhs`, compare conservative bounds on the possible *natures* of the two operands. Given operand *constraints* `C_lhs` and `C_rhs`, disjointness of `_natures_in_set(C_lhs)` and `_natures_in_set(C_rhs)` is sufficient.
- For `v ∈ S` and `v ∉ S`, first establish that every value the right operand may yield is a *set*. Compare a bound on the possible *natures* of `v` with a bound on the *natures* of values that can *belong* to the right-hand *sets*. For a known set `S`, `_natures_in_set(S)` supplies such a bound. For a finite collection of possible sets, the union of their `_natures_in_set` bounds suffices. An empty extension (such as `v ∈ {}`, where `_natures_in_set({})` is `{}`) establishes disjointness and may warn even when `v` is unconstrained and the right-hand expression yields a set normally.

During staging, the proof must hold in every permitted registry extension from the state in which the facts are established, including registry changes that operand evaluation can make before the test. An open trait's current lack of an implementation is insufficient on its own. After freezing, the proof uses the frozen registry. See [registry stability](../02_exec_model.md#registry-stability-of-constraints).

Emit the warning from source analysis using facts available in the comparison's own lexical scope. Call-site arguments, concrete captured values learned only from a particular invocation, and facts from inlining or specialized `result_space` analysis may narrow a result *value-range*. Those facts do not trigger this warning. Emit at most one warning with this code per comparison source span per run. If a proof is inconclusive, omit the warning.

> [!Note]
> An implementation can use a dedicated lexical flow-analysis pass that tracks declared and flow-refined *constraints* separately (descending into nested lambdas and predicates with their lexical *constraints* rather than runtime captures or specialized `result_space` queries), while sharing low-level set and refinement helpers. `_natures_in_set` can supply bounds for finite enumerations, unions, intersections, and sealed traits. A broad bound is sufficient whenever a tighter one would require executing program-supplied set operations. The warning analysis need not call those operations.

## 3. Worked examples

```chirp
1 == "hello"; // false, may warn
1 != "hello"; // true, may warn
1 == 2;       // false, both operands have nature int

let colors = enum { red, green };
let signals = enum { red, green };
colors.red == signals.red; // false, may warn

let ready(n: int) => n ∈ {"ready", "done"};  // false, may warn
let other(n: int) => n ∉ {"ready", "done"};  // true, may warn
let empty_check(x) => x ∈ {};                // false, may warn (empty target extension)

let equal(a, b) => a == b;
equal(a=1, b="hello"); // false, the call site alone does not trigger a warning

let accepts(v, S: _Set) => v ∈ S;
accepts(v=1, S={"ready", "done"}); // false, the call site alone does not trigger a warning

let check(a, b) => if (a ∈ int && b ∈ string) {
    a == b // false, may warn using the branch's refined constraints
} else {
    a == b
};

let mut x: int ∪ string = 1;
if (x ∈ int) {
    x = "now";
    x == "now"; // true, the earlier int refinement no longer applies
}

let mut y: int ∪ string = 1;
if (y ∈ int) {
    (do { y = "now"; "now" }) == y; // true, lhs reassigns y before rhs evaluates
}
```

If `tok.kind` has the *nature* `TokenKind`, `tok.kind ∈ .Eof` tests whether the *enum-value* has the `Eof` symbol. `tok.kind == .Eof` compares the *enum-value* with the *label-set* *value* itself and may warn. See [structural label sets](label_sets_and_match.md#label-sets).

## 4. Diagnostic wording and evaluation

For a disjoint belonging test, say that `∈` can never yield `true` or that `∉` can never yield `false`. These claims describe normal results. A *belonging* test may still diverge, **panic**, or encounter an **error**. The proof alone does not allow an implementation to skip operand evaluation or the test. See [belonging and non-belonging](../03_core_language.md#belonging-and-non-belonging) and [establishing facts](../02_exec_model.md#establishing-facts).

## 5. Implementation testing

Add `_expect_warning(code: string)` as a `pub final` binding in the [testing bootstrap](../../../lib/chirp/boot/05_testing.chirp). Under `--test`, each call records one expected warning with the given diagnostic code. Outside `--test`, the directive validates its argument and completes without a value, following the existing [harness directives](../../../tests/conformance/README.md#harness-directives-libchirpboot05_testingchirp).

Carry warnings separately from traps and bump the `--run-report` schema from `chirp-run-report/v3` to `chirp-run-report/v4`. Emit warning diagnostics with `"kind": "warning"` and a stable `"code"` field on both successful and failed runs, and include `"expected_warnings"` in the `"expectations"` event. Warnings do not affect the reported run outcome or exit code. The conformance runner checks recorded expectations against the completed report so a warning can match even if analysis emitted it before the directive ran. Each expectation requires a distinct warning with the same code. Match independently of rendered message text, diagnostic order, and the run outcome. A missing warning fails the fixture through the harness.

Use `disjoint-natures` for the warnings in this proposal. In the in-tree implementation suite, use a one-site fixture for each of the four operators (plus an empty-extension belonging case such as `x ∈ {}`) and check both the warning and the ordinary Boolean result. Verify warning absence at the report level for call-site specialization, invocation-specific captures, an open trait's current lack of an implementation, unreachable comparisons, a right operand that may yield a non-set, and a refinement invalidated by reassignment (both before the comparison and within `lhs` before `rhs`). Verify that repeated evaluation of one site produces at most one warning. Add runner coverage for a missing or mismatched warning and for repeated expectations that require distinct diagnostics. These implementation tests exercise warning emission when enabled. Language conformance permits implementations to omit the warning.

```chirp
_expect_warning("disjoint-natures");
_expect((1 ∈ {"ready", "done"}) == false);
```

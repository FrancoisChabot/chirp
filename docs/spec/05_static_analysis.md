# Chirp: Static analysis

## Proof of error freedom

State what must hold on every reachable path, including assignment inclusion, fixed slot checks and whole-record invariants for construction and calls, and exactly one value on normal return to a value context.

## Constraint propagation

Trace expression constraints through belonging tests, comparison sets and one-sided ranges (establishing that every possible bound's *nature* implements `_Orderable` for ordered prefixes, bounding candidate *natures* by the bound's *nature*, and reasoning from an unknown bound's *value-range*—such as disjointness or singleton equality for `==expr` and `!=expr`—while preserving operand evaluation and [registry-stability rules](02_exec_model.md#registry-stability-of-constraints)), member access, binary `+` and `-` (querying each possible left-operand nature's `_Add` or `_Sub` implementation `result_space` over `has { self: L, rhs: R }` and requiring `R ⊆ impl.rhs_domain`), unary `*` and indexing `base[idx]` (requiring `can_deref` / `can_index` and propagating `deref` / `index` `result_space` and target constraints), and calls using `belongs_range`, shape and struct constraints, and `result_space`. Identify the semantic obligations on which those approximations rely.

- **Result-space bounding:** For any *computation* formed with a fixed inline result *constraint* `R`, once established to satisfy `R`, its *value-range* over any valid argument *subset* `P` is bounded by `body_range(P) ∩ R`.
- **Target disjointness:** If `A` and `B` are established disjoint (`A ∩ B` is *coextensive* with `{}`), then `(@A) ∩ (@B)` is established disjoint.
- **Constructive factories and origins:** Static Chirp MUST recognize that invoking `_make_struct`, `_make_enum`, or `_make_trait` with an `origin` argument established to *belong* to `_origin` is *pure* (no generative *side-effect*), whereas omitting `origin` (or passing the fresh sentinel) is impure. When factory arguments (including `origin`) are statically known, Static Chirp may track the resulting *shape*, *struct-definition*, *enum-definition*, or *trait* directly; distinct syntactic definition sites and distinct `_mint_origin()` calls are statically established to yield non-*same* `_origin` *values*.
- **Recursive groups:** Whenever a `_lambda` entry in a `mutual { ... }` group has a declared *behavioral callable constraint* `C_k` (from `: C_k` or an inline result *constraint*), the proof floor MUST check each *signature* component of `C_k` inductively under the group's declared assumptions `G`, and MUST check `_is_pure` inductively under `j ∈ _pure_fn`. For a single-entry unannotated `_lambda` in `mutual { ... }`, the proof floor MUST include single-step nature widening from non-recursive branches (sufficient to infer `int` for `mutual { sum = fn(n: u32) => if (n == 0) { 0 } else { n + sum(n - 1) } }.sum` without annotation).
- **Leading unnamed arguments and pipes:** For every reachable leading-unnamed-argument call `callee(arg0, k1 = v1, ...)` (including desugared `|>` pipes), Static Chirp MUST establish that every *value* in `callee`'s *constraint* resolves the same valid target parameter rule without ambiguity and that the resulting completed call cannot encounter an **error**. Constraint propagation and control-flow refinement treat `lhs |> rhs` identically to its desugared call with `lhs` evaluated first.

### Dependent result constraints

When forming a lambda with a dependent result declaration, Static Chirp MUST prove over every admitted completed record and every reachable normal body return that the body yields a value and the result check cannot encounter an **error** in that return state. The proof MAY use parameter invariants, branch facts, checked promises, and facts stable across registry extensions. It permits divergence and **panic**.

For `keep(T: _nature, x | x ∈ T): T`, the supplied `x` and `T` retain their admitted values and intrinsic nature is immutable. A proof that `x` belongs to some possible `T` is insufficient. Signature belonging separately requires the signature's result computation to finish normally with a set for each reachable normal candidate return.

### Value-dispatched trait invocation

For a [*trait dispatcher* call](03_core_language.md#value-dispatched-trait-invocation), Static Chirp MUST establish successful implementation lookup, field selection, argument placement and admission, and any required value production for every reachable combination of callee and arguments in the frozen environment. The analyzer MAY use correlations among arguments, including equality of their *natures*. Independent belonging of two values to the *orderable trait* establishes no such equality.

The *value-range* of a dispatcher call MUST cover the result ranges of every reachable operation over its admitted arguments. A reachable operation that can complete normally without a *value* is permitted in a statement context. To establish that the call is *pure* or guaranteed to terminate, the corresponding property must hold for callee and argument evaluation and for every reachable invocation, including argument completion and admission.

During staging, positive facts about a registered pair remain valid across registry extensions. Exhaustive inference that relies on the absence of further implementations requires sealing, freezing, or independent evidence that restricts the possible receivers.

### Collection and set loops

For a [collection or set loop](03_core_language.md#collection-and-set-loops), Static Chirp MUST establish the source requirements and method admission over all reachable paths in the frozen environment. The analyzer MAY assume the enumeration and cursor **obligations**. An optimization of the set form's extra belonging test MUST preserve its observable outcome, including divergence and **panic**.

## Control-flow refinement

Describe how branch tests (including belonging `∈`, non-belonging `∉`, short-circuit `&&` and `||`, ordering comparisons `<`/`≤`/`>`/`≥`, dereference sets `@S`, and shape belonging tests) narrow bindings and member constraints, how reassignment changes available facts, and how reachable arms determine exhaustiveness and result constraints. Establishing `it ∈ @S` narrows both `it ∈ @_any` and `*it ∈ S`; for `cur: str.Iter`, arms covering `~@_any` and `@char` are exhaustive.

Use the frozen registry for refinements from branch tests, promises, and `belongs_range`. For example, if `x ∈ T` yields `false` for a trait `T`, the result holds across compiled calls for that value of `x`. Apply the [staging refinement rule](02_exec_model.md#bindings-and-constraints) to any facts carried forward from before freeze.

For reachability and exhaustiveness, every `match` arm selector evaluates to a *set* `S` covering `S` (to match a single *value* `v`, use `{v}` or `==v`). When using `belongs_range`, use the selector *set* as the receiver and the remaining subject candidates as its argument. For a known selector *set* `S` and remainder `R`, a successful arm narrows the body to `R ∩ S` and a failed test leaves `R \ S` for subsequent arms; for a *label set* `.L` over a subset `R` of an *enum-definition* `E`, a successful arm retains `E.L` if declared (and none otherwise), while a failed test removes only `E.L`.

## Promises and panics

> [!Note]
> - A successful `_promise(...)` establishes its condition for subsequent reasoning while the fact remains valid. If the condition yields `false`, the promise raises a **panic**.
> - A reachable `_panic(...)` call is accepted by Static Chirp (unlike a provably false reachable `_promise(false)`, which is a compilation **error**), triggers abnormal termination at runtime, and contributes the empty *value-range* `{}` to surrounding expressions and branches.
> - An implementation may omit the check if it proves that evaluating the condition completes normally with true and has no observable *side-effects*. An implementation that lacks that proof can run the check.
> - When an implementation accepts a program using a proof beyond the [proof floor](02_exec_model.md#establishing-facts), we recommend emitting a warning if it cannot establish the same fact using the floor alone. The warning can suggest `_promise(...)` when the condition can be checked at runtime.

Cover the facts established after a successful `_promise`, the runtime check, and the treatment of provably true and provably false predicates.

## Staging and analysis limits

Distinguish top-level evaluation from analysis of a callable body. Cover conservative answers and the cases where compilation requires a particular value or proof.

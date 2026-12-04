# Refinable IR for Dynamic and Static Chirp

Status — In Progress (Phase 1 IR/VM, Phase 2 unified IR analysis & warnings, AST walker retirement, in-place refinement, multi-materialization, and snapshot-frozen Static Chirp checking landed in `src/ir/`). Informs [Static analysis](../../spec/05_static_analysis.md) and [Compiled runtime](../../spec/06_compiled_runtime.md), and builds on [Execution model](../../spec/02_exec_model.md).

Migrate Dynamic Chirp from a direct AST tree walker to a CFG/SSA intermediate representation (IR) with explicit **error** guards and native support for multiple materializations per lexical lambda. The same IR serves as:

1. A faster execution engine for Dynamic Chirp (dense local slots, lightweight specialization, trivial call inlining, and early guard elimination).
2. A single, unified substrate for Chirp's existing static queries (`_is_pure`, `_is_terminating`, `result_space`, signature belonging, `mutual` validation, and lexical warnings).
3. The direct foundation for Static Chirp's proof of error freedom and downstream native/unboxed compilation.

## Motivation

Originally, the reference interpreter walked raw ASTs in three separate subsystems with duplicated environment and refinement logic:

- **Execution** (`src/ir/`): previously evaluated ASTs directly in `src/eval/exec/` (now retired; Dynamic Chirp executes through `src/ir/lower.rs` and `src/ir/vm.rs`).
- **Semantic analysis** (`src/ir/query.rs`, `src/ir/signatures.rs`, `src/ir/refine.rs`): previously walked ASTs in `src/eval/analysis/` (now retired; purity, termination, value-producer classification, enumeration finiteness, `result_space`, signature belonging, and `mutual` dependent-result checks all run on the IR).
- **Lexical warnings** (`src/ir/warnings.rs`): previously ran an AST walk in `src/eval/warnings.rs` (now retired; `disjoint-natures` runs on lowered IR templates).

Moving directly from a tree walker to a separate Static Chirp compiler would introduce a *fourth* semantic engine and create long-term drift between Dynamic Chirp's staging semantics and Static Chirp's proof engine.

Chirp's execution model makes a unified IR especially natural: Dynamic Chirp *is* the staging phase before freezing the *trait registry* for Static Chirp ([Sealing and freezing](../../spec/02_exec_model.md#sealing-and-freezing)). If both Dynamic and Static Chirp operate on the same IR—where Static Chirp simply runs refinement passes post-freeze until every reachable **error** guard is discharged—we get incremental performance wins immediately while retiring the AST walkers piece by piece.

## Core Architecture

### Two-level representation: `Template` vs. `Instance`

In Chirp, polymorphism is expressed through first-class *sets*, `_nature` parameters, *shapes* (`has { ... }`), *traits*, and dependent result *constraints* (e.g., `keep(T: _nature, x | x ∈ T): T` or `seq.map(xs, f)`). Static Chirp—and specializing Dynamic Chirp—will inevitably need multiple materializations of the same lexical lambda under different caller-supplied *constraints*.

To support this intrinsically without prematurely building complex heuristics, the IR separates **canonical lowering** from **materialization**:

- **Template (`TemplateId`)**: Lowered *once* per syntactic lambda (and per top-level module statement as a zero-parameter template that runs once on load, so no AST execution walker needs to remain).
  - Immutable and unspecialized.
  - Explicit CFG/SSA with dense parameter slots, capture slots, and local slots.
  - All surface sugar desugared: `|>` pipes, compound assignment (`+=`, etc.), path assignment (`a.b[i] = v`), labeled `break`/`continue`/`return`, and `match` arm dispatch.
  - Every potential **error** represented as an explicit guard instruction.
  - No concrete capture *values* or call-site *constraints* baked in.
- **Materialization (`InstanceId`)**: A mutable/refinable IR body cloned from a `TemplateId` under a `SpecializationKey`:
  - `SpecializationKey` captures the assumed entry state: `(capture_constraints, arg_constraints, registry_mode)` (where `FrozenSnapshot` also tracks `env_revision` alongside the trait registry revision).
  - Each `InstanceId` owns its own refined CFG/SSA, per-value inferred *constraints*, and a compact summary (refined result *constraint*, *purity*, termination, and whether any fallible guards remain).

Initially, Dynamic Chirp can materialize a single default `InstanceId` per `TemplateId` (using declared parameter *constraints* / `_any`). Adding per-call-site specialization later requires zero changes to the template IR.

### Decoupling *sameness* from materializations

In Chirp, closure *sameness* (`_same`) is defined by definition-site *origin* and captured *values* ([01_data_model.md](../../spec/01_data_model.md)), never by compiled representation:

- A first-class closure *value* retains its semantic identity (`origin` and captured *values*; its lowered `TemplateId` and materializations are tracked in `IrStore`).
- Call sites in the IR may resolve directly to any specialized `InstanceId`.
- Creating, deduplicating, merging, or discarding `InstanceId`s is strictly unobservable to `_same` and indirect calls.

## Explicit Guards and In-Place Refinement

### Guard instructions

Every runtime check that can raise an **error** is lowered to an explicit guard op rather than hidden inside a monolithic AST evaluator:

- `GuardBelongs(val, set, stable_required)` — binding initialization, reassignment, parameter admission, result check.
- `GuardValue(val)` — ensures normal completion supplies a *value* in a value context.
- `GuardCanDeref(val)` / `GuardCanIndex(base, idx)` — protocol preconditions for `*expr` and `base[idx]`.
- `GuardHasField(val, label)` — record/struct field existence.
- `GuardRequireSet(val)` / `GuardRequireBool(val)` / `GuardArithDomain(op, left, right)` / `GuardOrderable(left, right)` / `GuardSeqIndex(base, idx)` / `GuardEnumSetItem(source, item, loop_id)` — domain and protocol preconditions.
- `GuardPromise(cond)` / `GuardPromiseBelongs(val, set)` — `_promise(...)` (**panic** on `false`, **error** if `cond ∉ bool` or provably false in Static Chirp).

### Refinement passes

An in-place refinement pass walks an `Instance`'s CFG in dominance/dataflow order, maintaining a refined *constraint* for each SSA value (narrowed by branch tests `∈`, `∉`, `&&`, `||`, ordering comparisons, `@S`, `match` arm remainders, and checked `_promise` facts) and rewrites the IR:

1. **Guard elimination**: If a guard is proved to always succeed—*and* eliding it preserves observable behavior (no *side-effects*, divergence, or **panic** per [Establishing facts](../../spec/02_exec_model.md#establishing-facts))—remove the guard.
2. **Early error detection**: If a reachable guard is proved to always fail (e.g., disjoint *natures*, impossible range), fold it to an explicit `TrapError` (warning/early error in Dynamic Chirp; compilation **error** in Static Chirp).
3. **Branch pruning & devirtualization**: Fold constant/provable branch tests, eliminate unreachable blocks, and rewrite `DynamicCall` (including value-dispatched trait calls) into `DirectCall(InstanceId)` (or inline trivial callees) when the target is uniquely resolved.
4. **Static Chirp acceptance criterion**: Under a frozen *trait registry*, an `Instance` is proved error-free if and only if no reachable `Guard*` (other than retained `_promise` checks whose condition is proved `∈ bool` and not provably `false`) can raise an **error**.

### Loop-header widening (proof floor)

Because every `let mut` *binding* in Chirp MUST declare an explicit `: C` *constraint*, the declared *constraint* `C` serves as a built-in loop-header invariant:

- At a loop header (`while` / `for`), the proof floor widens each loop-carried `mut` *binding* `x` to its declared *constraint* `C` (and requires every assignment's right-hand side to provably satisfy `⊆ C` under the assumption `x ∈ C` at loop entry).
- Stronger inductive or range-narrowing analyses (e.g., proving `n` stays bounded by a loop condition `n < 255`) are permitted as optional enhancements above the floor, while an unguarded `let mut n: u8 = 0; while (...) { n += 1; }` is deliberately rejected.

## Registry Epochs, Snapshot Freezing, and Staging

During Dynamic Chirp staging, the *trait registry* is open and monotonic ([Open trait registry and staging](../../spec/02_exec_model.md#open-trait-registry-and-staging)), and `_import()` can be invoked imperatively at any time:

- Positive trait facts (`N` *implements* `T`), intrinsic *natures*, and sealed/excluded absences remain valid across all permitted extensions.
- Negative facts about open *traits* (`v ∈ ~T`, open-world exhaustiveness) and non-sealed dispatch assumptions can be invalidated by any effectful call (including `_import()` or `_implement()`) that advances the registry.

The IR separates **live open-registry refinement** from **snapshot-frozen compilation** via `registry_mode`:

- **`Open` (live Dynamic Chirp staging)**:
  - Cheap automatic refinement passes (e.g., after loading a module or on first/hot invocation) and explicit deep refinement (e.g., `refine(entry)` before an expensive workload) run directly in the live open environment.
  - Optimizations and guard eliminations backed solely by monotonic facts remain valid permanently across future `_import()` / `_implement()` calls.
  - Effectful calls act as *registry barriers* for negative open-trait facts; any specialization that speculatively relies on the current open-trait state is guarded by the registry revision counter and falls back / re-refines if the registry advances.
- **`FrozenSnapshot` (Static Chirp compilation)**:
  - Converting to Static Chirp (e.g., `compile(entry)`) freezes a **snapshot copy** of the current *trait registry* and reachable *value* graph from `entry`, rather than permanently locking the live staging environment.
  - Within the frozen snapshot, registry barriers collapse to no-ops and both presence and absence of *implementations* are permanent, enabling full closed-world Static Chirp verification and code generation.
  - The live staging environment remains open afterward, so a single staging script can stage definitions, compile one entry point, stage additional definitions or *implementations*, and compile another entry point independently.

## Multiple Materializations and Reconciliation

### Call-site progression

A call instruction starts in its general form and progressively specializes during refinement:

```text
DynamicCall (including value-dispatched trait calls)
    ──(callee/receiver narrowed)──▶ DirectCall(InstanceId) / NativeCall
    ──(small / trivial callee)────▶ Inlined CFG
```

Each `DirectCall(InstanceId)` reads the callee instance's summary (refined result *constraint*, *purity*, termination) to narrow the caller's downstream SSA values without re-analyzing the callee body.

### Subsumption, widening, and deduplication

To prevent unbounded specialization (e.g., calling a function with `{0}`, `{1}`, `{2}`, or recursive calls with shifting ranges), materialization lookup supports a reconciliation layer:

- **Exact & subsumption reuse**: Given a call site with argument *constraints* `C_call`, if an existing `InstanceId` for the same `TemplateId` has `C_call ⊆ C_existing` (and its result summary is sufficient for the caller, or passes Static Chirp's proof), reuse that `InstanceId` directly.
- **Widening & merging**: When a `TemplateId` exceeds a heuristic materialization budget (or recurses with non-identical keys), widen the `SpecializationKey` (for example, collapsing singleton literals to their intrinsic *natures* or declared parameter *constraints*, or joining integer ranges), materialize or reuse the widened `InstanceId` for new calls (with retroactive redirection of existing `DirectCall` sites as a future enhancement).
- **Recursive groups (`mutual`) and self-recursion**: Track active `(TemplateId, SpecializationKey)` pairs on a specialization stack. Re-entering an active template widens the key or applies the inductive assumption from [Establishing facts for recursive definitions](../../spec/02_exec_model.md#establishing-facts-for-recursive-definitions), preventing infinite specialization loops.

## Phased Migration Plan

### Phase 1 — Canonical IR + slot-based VM (Dynamic Chirp parity) [Landed]

- Defined the IR data structures (`Template`, `Instance`, basic blocks, SSA values/slots, explicit guards, call ops) in `src/ir/`.
- Implemented AST → `Template` lowering (desugaring `|>`, path/compound assignment, labeled control flow, and `match`).
- Materialized unspecialized `InstanceId`s per `TemplateId` and executed Dynamic Chirp on `IrVm` over boxed `Value`s.
- Validated parity against `chirp test`, `scripts/test_conformance.chirp`, and all `examples/`, and retired the AST execution walker (`src/eval/exec/`).

### Phase 2 — In-place refinement + unified analysis [Landed]

- Implemented CFG/SSA dataflow constraint propagation, branch refinement (including phi-condition refinement for short-circuit `&&`/`||`), guard elimination, and trivial call inlining/devirtualization in `src/ir/refine.rs`.
- Migrated `_is_pure`, `_is_terminating`, value-producer/predicate classification, enumeration finiteness (`normal_belonging_over`), `result_space`, signature belonging, recursive dependent-result validation, and lexical `disjoint-natures` warnings onto `src/ir/` (`query.rs`, `signatures.rs`, `warnings.rs`), retiring `src/eval/analysis/` and `src/eval/warnings.rs`.

### Phase 3 — Multi-materialization & Dynamic Chirp specialization [Partially Landed]

- Implemented multiple `InstanceId`s per `TemplateId` keyed by `(capture_constraints, arg_constraints, registry_mode)`, subsumption reuse, widening/deduplication, and registry revision tracking in `src/ir/specialize.rs`.
- Remaining: auto-trigger call-site specialization on hot/polymorphic sites during Dynamic Chirp execution.

### Phase 4 — Freeze boundary, Static Chirp checker, and compiled backend [Partially Landed]

- Implemented live open-mode refinement (`refine_open`) and snapshot-frozen Static Chirp checking (`compile_snapshot` / `verify_reachable_instances`) over reachable post-freeze `InstanceId`s in `src/ir/check.rs` ([05_static_analysis.md](../../spec/05_static_analysis.md)).
- Remaining: user-facing `compile`/`refine` API surface, unboxed representations (fixed-width integers, compact `str.Iter`, fixed-layout structs), and native JIT/AOT lowering ([06_compiled_runtime.md](../../spec/06_compiled_runtime.md)).

## Open Questions and Prerequisites

1. **Refinement and snapshot-freeze API surface**: Define the exact semantics and API shape for snapshot-based Static Chirp compilation (e.g., `compile(entry)`) and explicit Dynamic Chirp deep refinement (e.g., `refine(entry)`), including how snapshot freezing interacts with [Sealing and freezing](../../spec/02_exec_model.md#sealing-and-freezing), what values/resources are permitted in a frozen snapshot, and when cheap automatic refinement triggers during staging.
2. **Materialization budget and reconciliation heuristics**: What triggers widening/merging (per-template cap, call-site depth, singleton-literal threshold), and how should Static Chirp distinguish "widened for code-size deduplication" from "narrow specialization required for error-freedom proof"?
3. **FFI metadata uniformity**: Ensure `format="ffi"` symbols ([FFI proposal](./ffi.md)) expose the exact same purity, termination, and result-constraint descriptors to the IR call ops as built-in `NativeId`s, including `dynamic_only` / `static_only` mode checks in frozen snapshots.

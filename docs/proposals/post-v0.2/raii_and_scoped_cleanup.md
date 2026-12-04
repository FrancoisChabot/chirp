# RAII and Scoped Resource Cleanup

Status — Draft (exploratory). Coordinates with [Async and Concurrency](async_and_concurrency.md), [Memory and Pointers](memory_and_pointers.md), and [Baseline standard library sketch](baseline_stdlib.md).

Explore whether Chirp should introduce RAII or a lighter-weight scoped-cleanup mechanism tied to *bindings* or lexical scopes, and document why naive trait-based or value-based RAII conflicts with Chirp's current data and execution model.

## Motivation

Chirp currently manages scoped OS and memory resources through **callback combinators** (`fs.with_temp_file`, `mem.with_slot`, and proposed `async.with_scope`). This requires zero language changes and guarantees cleanup on normal exit, early exit, and **panic**, but has two recurring ergonomic costs:

1. **Capture-by-value with `let mut`:** Because closures capture outer *bindings* by value ([Bindings and constraints](../../spec/02_exec_model.md#bindings-and-constraints)), code inside a callback cannot mutate an outer `let mut` accumulator.
2. **Control flow and nesting:** `return`, `break`, and `continue` inside a callback target the callback lambda rather than the enclosing function or loop, and acquiring several resources creates nested callback pyramids.

The question is whether Chirp should introduce a language-level cleanup mechanism — and if so, whether true RAII (making it impossible to forget cleanup) is even compatible with Chirp's data model.

## Why Naive RAII Fails in Chirp

### 1. Value-level RAII (`Drop` + move semantics)

In C++ and Rust, destructors are attached to *values* and enforced via move semantics and ownership tracking. In Chirp, *values* are immutable and freely copyable, *bindings* are non-aliasable, and closures capture *bindings* by value. Attaching destructors to *values* would require introducing affine/linear ownership, move semantics, and borrow checking across the language — directly contradicting Chirp's core simplicity.

### 2. Mandatory `_Closable` *trait* on a *nature*

Suppose we instead try to tie cleanup to *bindings* using a `_Closable` *trait* and a `using x = ...;` binding form, while forbidding ordinary `let x = ...;` from binding a `_Closable` *value* so cleanup cannot be forgotten:

- **Wreaks havoc on generic code:** Every ordinary binding `let v = foo();` in Static Chirp would have to prove that `foo()` can *never* yield a *value* *belonging* to `_Closable` (`result_space ∩ _Closable = {}`). Any generic function constrained to `_any`, a structural *shape*, or an open *trait* would fail or have to propagate `∩ (~_Closable)` everywhere — and in Dynamic Chirp while `_Closable` is open, `~_Closable` isn't even registry-stable without sealing `_Closable` ([Registry stability of constraints](../../spec/02_exec_model.md#registry-stability-of-constraints)).
- **Aliasing within the scope:** Even inside a `using` block, *values* are copyable (`let s2 = s;`, storing `s` in a `_record` or `_seq`, passing `s` to a helper). Those copies are ordinary *bindings* holding a `_Closable` *value*, so the rule immediately has to distinguish "newly created `_Closable`" from "copied `_Closable`" — which is just move/ownership tracking in disguise.

Therefore, **a `_Closable` *trait* slapped onto an ordinary *nature* cannot enforce RAII** without breaking generic code or introducing ownership tracking.

## Viable Design Space

If `open_scope()` cannot simply be an ordinary *callable* returning a `_Closable` *value*, there are four distinct options:

### Option 1: Keep callback combinators (status quo)

Continue using `with_temp_file`, `with_slot`, `with_scope`, etc.

- **Pros:** Zero language complexity; 100% compatible with Chirp's data model; impossible to forget cleanup; resource handles cannot be acquired outside a cleanup boundary.
- **Cons:** Callback pyramids for multiple resources; cannot mutate outer `let mut` *bindings*; `return`/`break`/`continue` do not cross callback boundaries.

### Option 2: Lexical `defer` (cleanup without RAII)

Add a `defer <stmt-or-block>` construct (Go / Zig / Swift style) that registers cleanup to execute in LIFO order when the enclosing block or *invocation* exits (normally, via `return`/`break`/`continue`, or via **panic**).

```chirp
let scope = async.open_scope();
defer async.close_scope(scope);

let mut tally: Tally = { passed = 0, failed = 0, xfailed = 0, xpassed = 0 };
// `tally`, `return`, `break`, `continue` all work in the same lexical scope.
```

- **Pros:** Tiny language addition; no new *trait*, no taint on `_any`, no impact on generic code; works for arbitrary ad-hoc cleanup (`defer fs.remove_file(p);`), not just handles; solves both `let mut` and control-flow friction.
- **Cons:** **Not RAII** — forgetting `defer` silently leaks the resource. Escaping a handle out of the block produces a closed handle (runtime **error** / **obligation** violation on use, matching freed `_ptr` in [Memory and Pointers](memory_and_pointers.md#validity-lifetime-and-obligations)).

### Option 3: Opt-in `using` + `_Closable` (sugar over `defer`, not enforced RAII)

Allow `using x = expr;` where `x` MUST *belong* to `_Closable`, invoking `_Closable.close(x)` when the *binding* `x` leaves scope — while **still allowing** ordinary `let x = expr;` without checking `_Closable`.

- **Pros:** Slightly more concise than `let` + `defer` for handles; no havoc on generic code; copying `let y = x;` does not duplicate cleanup because cleanup is attached to the `using` *binding*, not the *value*.
- **Cons:** Still **not enforced RAII** (forgetting `using` still leaks). Introduces a new binding modifier and built-in *trait* for a modest convenience over `defer`, and still allows handles to escape their scope.

### Option 4: Opaque inert descriptors (`bookended` + `using` — rough sketch)

> [!Note]
> The syntax and naming below are a very rough sketch of a direction, not a concrete syntax proposal.

Instead of `open_scope()` returning an open `Scope` *value*, a resource constructor returns an **opaque, inert descriptor *value*** that seals its `on_open` and `on_close` *callables* together so neither can be invoked directly outside a scoped binding:

```chirp
// Rough sketch: `bookended` produces a descriptor factory whose `on_open` / `on_close`
// are opaque and cannot be called directly.
let open_close = bookended {
    on_open = fn(pos vi: int) => /* acquire resource, return exposed value (or { value, state }) */ 12,
    on_close = fn(pos handle) { /* release resource */ },
};

// Constructing descriptors is inert (and can be pure); nothing is opened yet.
let tmp_a = open_close(3);
let tmp_b = open_close(4);

// Opening is a syntactic binding form tied to the enclosing block's LIFO exit stack:
using va = tmp_a;
using vb = tmp_b;
// (or a syntactic `let va = _open(tmp_a);` form restricted to binding initializers)
```

Execution of `using va = tmp_a;` requires **no CPS or delimited continuations**:

1. Evaluate `tmp_a` (MUST yield an inert `bookended` descriptor).
2. Invoke its sealed `on_open` with the captured arguments, binding the result to `va` in the current lexical scope.
3. Push its sealed `on_close` onto the enclosing block's LIFO exit/unwind stack (running on normal exit, `return`, `break`, `continue`, or **panic**).

Key properties and open edges of this direction:

- **Pros:** Genuine, unforgeable cleanup (you cannot run `on_open` without scheduling `on_close`); zero taint on `_any` or generic code (`let d = open_close(3);` is just an ordinary inert *value*); no CPS machinery; outer `let mut` and `return`/`break`/`continue` work natively in the enclosing lexical scope.
- **Opening MUST be syntactic, not a first-class `_Callable`:** If `_open` were an ordinary *callable*, callers could discard its result or pass it to `seq.map(...)` without a block-exit tie. Restricting opening to a binding form (`using va = ...;` or syntactic `let va = _open(...);`) keeps cleanup airtight.
- **Passing state from `on_open` to `on_close`:** Because sibling closures cannot share a `let mut` *binding*, `on_close` needs context from `on_open` — either receiving `on_open`'s returned *value* directly, or receiving a private cleanup token separated from the exposed *value* (e.g., `on_open` returning `{ value, cleanup }`).
- **Fallible `on_open`:** When `on_open` yields a failure union (such as `string ∪ FsError`), either `on_close` accepts the union and no-ops on error, or `on_close` is only invoked when the opened *value* *belongs* to `on_close`'s parameter space.
- **Escape caveat remains:** `va` is still an ordinary copyable *value*, so returning `va` out of the block yields a closed handle (cleanup still ran, so nothing leaked, but use-after-close remains a runtime **error** / **obligation** violation unless Chirp later adds non-escaping *bindings*).

*(A heavier variant of this idea uses full lexical CPS / single-shot delimited blocks so arbitrary wrapper code can bracket the rest of the block; splitting into `{ on_open, on_close }` achieves the same unforgeability with far simpler execution semantics.)*

#### Trait-based variant: `_Bookendable` (rough sketch)

Instead of a dedicated `bookended` special form, the same inert-descriptor pattern can be expressed as a built-in protocol *trait* `_Bookendable` (mirroring `_Enumerable` / `_Cursor`):

```chirp
// Case study: temporary file
do {
    let spec = fs.temp_file(suffix=".jsonl"); // inert descriptor (pure)
    with tmp_file = _begin(spec);             // visibly effectful; schedules cleanup on block exit

    // ... use tmp_file ...
} // block ends: `on_close` runs automatically (no explicit `_end()`)
```

- Any descriptor `struct` (such as `TempFileSpec` or `ScopeSpec`) *implements* `_Bookendable` with `on_open` and `on_close`.
- Writing `with tmp_file = _begin(spec);` (rather than `using tmp_file = spec;`) keeps the *external side-effect* visually explicit at the binding site.
- **No explicit `_end()`:** Cleanup is strictly tied to lexical block exit (avoiding double-close and branch-tracking complexity). Early release is expressed naturally by narrowing the enclosing `do { ... }` block.
- **Passing state to `on_close` while exposing a *value* to client code:**
  - *Split `{ value, state }` shape:* `on_open(pos self: Self)` yields `{ value = v, state = s }`; `tmp_file` is bound to `v`, while `s` stays private to the exit stack and is passed to `on_close(pos self: Self, pos state: S)` on scope exit. This also handles fallible `on_open` cleanly (`{ value = FsError(...), state = nothing }`, where `on_close` no-ops on `nothing`).
  - *Single-value shape:* `on_open(pos self: Self)` yields `v`, which is both bound to `tmp_file` and passed to `on_close(pos self: Self, pos value: V)`.
- **Trade-off vs. sealed `bookended`:** Because Chirp *trait* methods are publicly callable (`_Bookendable[T].on_open(spec)`), a caller can *deliberately* bypass `with`/`_begin` (similar to calling `__enter__()` manually in Python), though accidental leaks via ordinary `let spec = ...;` remain impossible because the descriptor itself is inert.

## Summary Comparison

| Approach | Prevents forgetting cleanup? | Generic code / `_any` intact? | `let mut` & `return`/`break` work? | Language complexity |
|---|---|---|---|---|
| Callback combinators (status quo) | Yes | Yes | No | None |
| `defer` | No | Yes | Yes | Low |
| Opt-in `using` + `_Closable` | No | Yes | Yes | Low–Medium |
| Enforced `_Closable` on *natures* | Yes | **No** (breaks `_any`) | Yes | High |
| Opaque inert descriptors (`bookended` + `using`) | Yes | Yes | Yes | Medium |
| Value-level `Drop` + moves | Yes | **No** (splits copy/linear) | Yes | Very High |

## Open Questions

1. **Is callback friction actually painful enough to warrant syntax?** Wait until real Chirp programs (such as parallel [test_conformance.chirp](../../../scripts/test_conformance.chirp) and FFI/memory code) exercise callback combinators heavily before committing to any language-level cleanup construct.
2. **`defer` vs. opaque inert descriptors:** If syntax is eventually warranted, is a simple `defer` (accepting that resource leaks are not statically prevented, consistent with `mem.alloc`/`mem.free` in [Memory and Pointers](memory_and_pointers.md)) more Chirp-like than introducing `bookended` descriptors and `using`?
3. **Interaction with **panic**:** Under `defer` or `using`, if cleanup itself **panics** while unwinding from an earlier **panic**, does the runtime abort immediately (double-panic) or record both?
4. **Preventing handle escape:** If a handle (`Scope`, `File`, `_ptr`) escapes a `using` or `defer` block, is runtime liveness checking in Dynamic Chirp + **obligation** in Static Chirp sufficient, or would Chirp ever want non-escaping second-class *bindings*?

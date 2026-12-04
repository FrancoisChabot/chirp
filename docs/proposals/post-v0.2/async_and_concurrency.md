# Async and Concurrency

Status — Draft (early direction). Coordinates with [Memory and Pointers](memory_and_pointers.md) and [Baseline standard library sketch](baseline_stdlib.md); motivated immediately by parallelizing [test_conformance.chirp](../../../scripts/test_conformance.chirp).

Outline a unified asynchronicity and concurrency model covering subprocesses (`std/process`), file I/O (`std/fs`), networking (`std/net`), and multithreading (`std/work`), using structured scopes and Go/D-inspired thread isolation as the semantic baseline while allowing single-threaded async host operations (starting with subprocesses) to land first.

## Motivation

Chirp needs a coherent story for concurrent and asynchronous operations across four domains:

1. **Subprocesses** (`std/process`) — immediate driver: running conformance fixtures concurrently in [test_conformance.chirp](../../../scripts/test_conformance.chirp) without implementing Chirp multithreading first.
2. **File I/O** (`std/fs`) — overlapping disk reads/writes with other work.
3. **Networking** (`std/net`) — concurrent sockets, timers, and streaming I/O.
4. **Multithreading** (`std/work`) — CPU-bound parallel execution across OS threads.

Multithreading is the most hazardous of the four, so its isolation rules should serve as the **semantic baseline** from the start — boxed in design-wise now so that single-threaded async I/O and subprocesses share the same conceptual model and waiting surface without requiring a full multithreaded runtime upfront.

## Core Principles

1. **All async and concurrency operations are *external side-effects*.** Starting an in-flight operation, waiting on it, sending/receiving on a channel, and spawning a thread are impure ([Side-effects and purity](../../spec/02_exec_model.md#side-effects-and-purity)), keeping them out of predicate *sets*, `struct` invariants, dependent result *constraints*, and *trait* interface factories.
2. **Structured concurrency by default.** Because Chirp currently has no destructors or RAII ([Baseline stdlib: Guiding constraints](baseline_stdlib.md#guiding-constraints)), freely escapable async handles would leak child processes, sockets, or detached threads on early `return`, `break`, or **panic**. In-flight operations are bound to a lexical `Scope` that cancels and reaps/joins all remaining work on exit.
3. **Go/D-inspired thread isolation.** Cross-thread communication is restricted to language-marshalled message queues (`Chan(C)`), with a narrow, explicit carveout for read-only memory sharing anchored in [Memory and Pointers](memory_and_pointers.md).
4. **Staged implementation.** A single-threaded Chirp runtime can execute `N` concurrent host operations (subprocesses, sockets, file reads) through the host OS / runtime event loop while Chirp code itself remains single-threaded. Multithreading plugs into the same `Scope` / `Task` / `Chan` / `wait_any` surface later.

## Baseline Model: `Scope`, `Task(R)`, `Chan(C)`, and `wait_any`

### Structured `Scope`

`with_scope(pos body)` creates a `Scope`, passes it to `body`, and guarantees that before `with_scope` exits — whether by normal completion, control transfer, **error**, or **panic** — every in-flight operation spawned into that `Scope` is cancelled and reaped/joined.

Using a `Scope` after its `with_scope` call has exited (for example, if a closure captured it and escaped) is an **error** (or **obligation** violation in Static Chirp).

### One-shot `Task(R)`

A `Task(R)` represents a single in-flight operation owned by a `Scope` that will resolve to a *value* *belonging* to `R`:

- Subprocess: `process.spawn_capture(scope, argv, timeout=...)` → `Task(process.CaptureResult)`
- File read: `fs.spawn_read_text(scope, path)` → `Task(string ∪ fs.FsError)`
- Network op: `net.spawn_read(scope, ...)` → `Task(...)`
- Future thread: `work.spawn(scope, f)` → `Task(R ∪ Panicked)` (see [Open questions](#open-questions))

Waiting primitives:

- `wait(pos task: Task(R)): R` — blocks the current execution until `task` completes and yields its result.
- `wait_any(pos tasks: non_empty)` — blocks until at least one `Task` in `tasks` completes and yields `{ index: u64, value: R }` (where `index` identifies the completed entry in `tasks`).
- Optional `cancel(pos task)` — requests early cancellation of a single task without tearing down the whole `Scope`.

### Multi-shot `Chan(C)` and `select`

For cross-thread communication, fan-in, and streaming I/O (pipes, sockets, timers), `Chan(C)` provides a bounded or unbounded language-marshalled message queue carrying *values* *belonging* to `C`:

- `send(chan, value)` — delivers `value` (which MUST *belong* to `C` and satisfy `_Sendable` for cross-thread channels).
- `recv(chan)` — yields a *value* in `C ∪ Closed`.
- `select(...)` — multiplexes across a mix of `Task` completions, `Chan` sends/receives, and timers.

### Concrete Sketch: Parallel Conformance Runner

With only `with_scope`, `process.spawn_capture`, and `wait_any` (and a single-threaded Chirp VM), [test_conformance.chirp](../../../scripts/test_conformance.chirp) can run `jobs` fixtures in parallel:

```chirp
let async = _import("std/async");
let process = _import("std/process");
let seq = _import("std/seq");

let tally = async.with_scope(fn(pos scope: async.Scope) {
    let mut next_idx: u64 = 0;
    let mut active: _seq_of(has {
        path: string,
        report_path: string,
        task: async.Task(process.CaptureResult),
    }) = [];
    let mut tally: Tally = { passed = 0, failed = 0, xfailed = 0, xpassed = 0 };

    while (next_idx < seq.len(paths) || !seq.is_empty(active)) {
        while (seq.len(active) < jobs && next_idx < seq.len(paths)) {
            let p = paths[next_idx];
            next_idx += 1;
            let report_path = path_mod.join(tmp_dir, str.format("{}.jsonl", [next_idx]));
            let task = process.spawn_capture(
                scope=scope,
                argv=[chirp_bin, "--test", "--run-report", report_path, path_mod.join(root, p)],
                timeout=timeout,
            );
            active = seq.push(active, { path = p, report_path = report_path, task = task });
        }

        let { index, value } = async.wait_any(
            seq.map(active, fn(pos entry) => entry.task),
        );
        let done = active[index];
        active = remove_at(active, index);

        let result = finish_fixture(path=done.path, report_path=done.report_path, child=value);
        show_result(p=done.path, result=result);
        // update tally ...
    }

    tally
});
```

Higher-level helpers (such as `async.fold_bounded(items, limit, initial, start, step)`) can be written in pure Chirp on top of `with_scope` + `wait_any`.

Note two ergonomic interactions revealed by this sketch:

- **Capture-by-value with `let mut`:** Because closures capture outer *bindings* by value ([Bindings and constraints](../../spec/02_exec_model.md#bindings-and-constraints)), `tally` is declared inside `with_scope` and returned rather than mutated from outside.
- **Per-task temporary resources:** A synchronous callback like `fs.with_temp_file` deletes its file when the callback returns, so it cannot wrap a `spawn_capture` call whose `Task` outlives the callback. Either a single `fs.with_temp_dir` wraps the whole `with_scope`, or `Scope` supports `scope.defer(...)` / scope-attached resources.

## Multithreading Semantic Baseline (Boxed In)

Chirp's existing data model eliminates most traditional shared-memory hazards by construction: *values* are immutable, *bindings* are non-aliasable, and closures capture outer *bindings* by value. Ordinary `int`, `char`, `string`, `bool`, `_seq`, `_record`, `struct`, and `enum` *values* have no shared mutable state to race on.

The remaining hazards are boxed in by four rules:

### 1. Cross-thread boundary: `_Sendable`

Define a built-in *set* / *trait* `_Sendable` characterizing *values* that may cross a thread boundary (via `work.spawn` captures/results or `Chan(C)` messages):

- **Included:** immutable primitives (`int`, `char`, `string`, `bool`, enums, labels, origins, natures), composite *values* (`_seq`, `_record`, `struct`) whose elements/members are `_Sendable`, and *callables* whose captured *values* are `_Sendable`.
- **Excluded:** raw pointers (`_ptr`, `Ptr(R)`, `Span(R)`), future mutable heap cells (`Cell(C)`), and scope-bound or thread-bound OS handles. Any `struct`, `_record`, `_seq`, or closure containing a non-`_Sendable` *value* is itself not `_Sendable`.

Because `_Sendable` *values* are deeply immutable, "language-marshalled" permits either deep copying or transparent shared-reference representation (e.g., atomic reference counting inside the runtime) with identical observable semantics.

### 2. Read-only memory sharing carveout

[Memory and Pointers](memory_and_pointers.md#keeping-dereference-sets-s-pure) anticipates **frozen / immutable memory views** (`FrozenSpan(R)`) whose backing bytes can no longer be written and whose `_Dereferenceable.deref` is therefore *pure* rather than an *external side-effect*.

- Because no writer exists, concurrent reads through a frozen memory view are race-free, so a frozen view MAY satisfy `_Sendable` for zero-copy read-only sharing across threads.
- **Lifetime:** Either the frozen view is tied to a `Scope` (which guarantees all worker threads exit before the backing allocation can be freed, requiring no reference counting in Static Chirp), or it is backed by a runtime-managed immutable byte buffer (`std/bytes`).

### 3. Open *trait registry* rule during staging

In Dynamic Chirp before freezing, registering, excluding, or sealing a *trait* mutates the environment's *trait registry* ([Open trait registry and staging](../../spec/02_exec_model.md#open-trait-registry-and-staging)).

- Worker threads run against a **read-only snapshot** (or frozen state) of the *trait registry* captured at spawn time.
- Attempting to register (`impl` / `_implement`), exclude (`_exclude`), or seal (`_seal_trait`) a *trait* from a worker thread is an **error**.
- This avoids cross-thread races on registry stability and matches Static Chirp, where the *trait registry* is always frozen.

### 4. Host process-global state

OS process state (`stdout`, `stderr`, `cwd`, `env`) is shared across threads. Operations reading or writing it are already impure *external side-effects*; any future mutating operations on `cwd` or `env` would carry explicit thread-safety caveats.

## Alternatives Considered

### Alternative 1: Go-style direct-style fibers / goroutines

Blocking calls (`process.capture`, `fs.read_text`, `net.read`, `chan.recv`) transparently yield the current fiber to a scheduler, coordinated by `go`-style scoped spawns, channels, and `select`.

- **Pros:** No sync/async API duplication (`process.capture` works both sequentially and concurrently); `fs.with_temp_file` and `let mut` loops compose naturally inside each fiber.
- **Cons:** Requires stackful fibers or M:N scheduling in both the Dynamic Chirp interpreter and the Static Chirp compiled runtime before *any* concurrency (even subprocesses) can work.
- **Relationship to baseline:** If Chirp adds fibers later, `Scope`, `Chan(C)`, `_Sendable`, and `select` carry over directly; `spawn_capture` simply becomes a thin wrapper around spawning a fiber that calls `process.capture`.

### Alternative 2: Channel-only / Actor model (no `Task(R)`)

Every asynchronous operation (subprocess, file read, socket, thread) delivers its completion *value* onto a channel (either a 1-shot `Recv(R)` or a shared inbox `Chan(...)`), making `recv` / `select` the sole waiting mechanism.

- **Pros:** One fewer primitive (`Task(R)` collapses into 1-shot `Recv(R)`), very uniform fan-in for heterogeneous events.
- **Cons:** A channel endpoint does not naturally express ownership or cancellation of a specific producer (e.g., killing one timed-out subprocess), so structured cancellation still needs a `Scope` + handle or explicit cancellation tokens.

### Alternative 3: Stackless `async` / `await` (function coloring)

Introduce `async fn` and `await` syntax compiled to state machines (Rust/JS style).

- **Pros:** Minimal per-task memory footprint for massive I/O concurrency in Static Chirp without stackful fibers.
- **Cons:** Splits the entire language and stdlib into sync and async colors; interacts poorly with first-class `_Callable` protocols (`_Set`, `_Enumerable`, `_Orderable`, `seq.map`, `cli.run`) unless protocols are duplicated or effect-polymorphic.

### Alternative 4: Subprocess-only batch helper (`process.capture_many`)

Add a single `std/process.capture_many(commands, jobs)` host function to unblock [test_conformance.chirp](../../../scripts/test_conformance.chirp) without introducing an async model yet.

- **Pros:** Smallest possible short-term implementation.
- **Cons:** One-off API that does not generalize to streaming progress, per-task temp files, `std/fs`, `std/net`, or `std/work`.

## Resource Cleanup and Binding-Tied RAII

Callback-based scoping (`with_scope`, `fs.with_temp_file`, `mem.with_slot`) is simple and requires zero language changes, but has two recurring frictions in Chirp:

1. **Capture-by-value:** Callbacks cannot mutate outer `let mut` *bindings*, forcing accumulators inside the callback or into fold-style APIs.
2. **Control flow and nesting:** `return`, `break`, and `continue` target the callback lambda rather than the enclosing function/loop, and multiple scoped resources create nested pyramids.

Three cleanup models are worth comparing:

1. **Value-level RAII (`Drop` + move semantics, C++/Rust style):** Poor fit for Chirp. Chirp *values* are immutable and freely copyable; attaching destructors to *values* would require ownership/move semantics and borrow checking across the language.
2. **Lexical `defer` (Go/Zig/Swift style):** `defer { ... }` registers cleanup to run when the enclosing block or invocation exits (normally, via `return`/`break`/`continue`, or via **panic**). Keeps *values* copyable and avoids callback nesting without introducing resource ownership rules.
3. **Binding-tied cleanup (`using` / `let with` + a `_Closable` *trait*):** A binding form (e.g., `using scope = async.open_scope();`) attaches cleanup to the **binding's** lexical lifetime rather than the *value*. Copying the *value* (`let s2 = scope;`) does not duplicate or transfer cleanup; only the `using` *binding* invokes `_Closable.close` on scope exit.

Both (2) and (3) preserve Chirp's immutable *value* model while keeping `let mut` and control flow in the same lexical scope. Their shared trade-off is that a handle copied out of its lexical scope can be observed after close, which becomes a runtime **error** (or **obligation** violation in Static Chirp) — the same safety tier already accepted for freed `_ptr` in [Memory and Pointers](memory_and_pointers.md#validity-lifetime-and-obligations).

For a deeper analysis of why mandatory `_Closable` *traits* conflict with Chirp's data model and what an unforgeable `using` mechanism would actually require, see [RAII and Scoped Resource Cleanup](raii_and_scoped_cleanup.md).

## Open Questions

1. **Worker **panic** semantics:** When a spawned thread (or future async task) **panics**, should it abort the enclosing `Scope` and propagate the **panic** (structured-concurrency default), or resolve the `Task` to a union arm (`R ∪ Panicked`) matching Chirp's set-union error style?
2. **Callback scopes vs. `defer` / `using`:** Should `std/async` start with `with_scope` callbacks (zero syntax changes) and treat `defer` / `using` as a separate core-language proposal, or should binding-tied cleanup be designed first?
3. **Defining `_Sendable`:** Should `_Sendable` be a built-in *trait* (with automatic or explicit `impl`s) or a structural built-in *set* computed recursively over a *value*'s *nature* and fields?
4. **Dynamic `wait_any` vs. `Scope` completion queue:** Is `wait_any(tasks)` returning `{ index, value }` ergonomic enough, or should `Scope` / `TaskGroup` directly support tagged tasks and `wait_next()` so callers don't manually maintain parallel `_seq` arrays?
5. **Cancellation of blocking host I/O:** Subprocesses can be killed and sockets closed/cancelled cleanly, whereas blocking OS file reads are not universally cancellable without a host I/O thread pool. What should `Scope` exit guarantee for in-flight `std/fs` ops?

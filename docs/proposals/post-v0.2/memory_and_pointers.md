# Memory and Pointers

Status — Draft (early direction). Depends on [FFI (`format="ffi"`)](../v0.2/ffi.md) for C-ABI interop context and informs [Compiled runtime: Address ranges and dereferencing](../../spec/06_compiled_runtime.md#address-ranges-and-dereferencing).

Introduce a conservative memory and pointer model in which memory reads, writes, allocations, and deallocations are *external side-effects*, and expand `_Dereferenceable` (mirroring `_Callable`) alongside a companion `_Writable` *trait* so pointers support `*p` and `*p = v` while preserving immutable *value* semantics, *purity* guarantees, and *constraint* soundness without requiring a borrow checker or alias analysis.

## Motivation

Chirp's core execution model keeps *bindings* non-aliasable and *values* immutable ([Bindings and constraints](../../spec/02_exec_model.md#bindings-and-constraints)). That keeps high-level Chirp simple and sound, but several planned capabilities need direct access to linear memory:

- **C FFI Phase 2 (`abi: "c"`)**: Passing and receiving raw pointers, opaque handles, out-parameters, and C buffers ([FFI proposal](../v0.2/ffi.md#phase-2-sketch-normalized-c-abi-abi-c-and-chirp-bindgen)).
- **Systems and I/O buffers**: Reading and writing fixed-width binary formats, OS syscalls, and memory-mapped regions without copying through high-level abstractions on every byte.
- **Custom allocators and low-level data structures**: Building arenas, slabs, and zero-copy spans in Chirp itself.

Rather than designing a full ownership, lifetime, and aliasing discipline upfront, this proposal establishes a conservative, sound semantic baseline: **treat memory access as an external side-effect with opaque aliasing by default**, with explicit hardware-volatile primitives where elision must be permanently forbidden. Stronger optimization and encapsulation mechanisms can then be layered on later as sound refinements or explicit **obligations**.

## Core Principles

1. **Memory R/W are *external side-effects*.** Reading from or writing to memory is impure ([Side-effects and purity](../../spec/02_exec_model.md#side-effects-and-purity)), keeping memory reads out of predicate *sets*, `struct` invariants, and dependent result *constraints*.
2. **Conservatively opaque by default; explicitly volatile for MMIO.** Default memory operations assume unknown external code or actors may observe or mutate reachable memory (so no reordering, merging, or CSE across effects without a proof of isolation). Explicit `read_volatile` / `write_volatile` operations permanently forbid elision and reordering even on provably local memory (for MMIO and hardware registers).
3. **Pointers are immutable *values* with provenance-respecting *sameness*.** A pointer is an ordinary immutable *value*. `_same(p, q)` compares both provenance and address (never memory contents), preserving substitutability; numeric address comparison is explicit via `mem.addr(p)`.
4. **No aliasing of *bindings*.** This proposal does NOT introduce an address-of operator (`&x`) on Chirp *bindings* (`let` / `let mut`). Local *bindings* remain non-aliasable.
5. **Unified `*p` via relaxed `_Dereferenceable`, while keeping `@S` *pure*.** `_Dereferenceable` mirrors `_Callable` by allowing `deref` to be either *pure* or *impure*, while *dereference sets* `@S` remain strictly *pure*.

## Core *Natures* and Representations

### Untargeted raw pointer (`_ptr`)

A built-in *nature* `_ptr` represents a non-null, untargeted address in linear memory (analogous to C's non-null `void*`).

- **Non-null by construction:** `_ptr` excludes the null address. Nullable pointers are modeled using Chirp's standard *set* unions — `optional(_ptr)` (`_ptr ∪ {nothing}`) — matching Chirp's general absence model.
- **Address and provenance:** Conceptually, a `_ptr` *value* carries an address and allocation provenance.
- **Sameness:** `_same(p, q)` on `_ptr` *values* is *pure*, always terminates, never inspects memory, and never depends on the *trait registry*. Two `_ptr` *values* are the *same* if and only if they have the same provenance and the same address.
  - Because `_same` implies substitutability throughout Chirp's specification, including provenance prevents substituting a one-past-the-end pointer of one allocation for an adjacent allocation's base pointer at the same numeric address.
  - Explicit numeric inspection is provided via `mem.addr(p): u64` (or `usize`).
- **Pointer arithmetic:** Offsetting a pointer by a signed byte count yields a new `_ptr` *value* preserving provenance. Offsetting does not access memory (producing a null address or wrapping out of the address space is an **error** / **obligation** violation).

### Targeted pointers (`Ptr(R)`) and bounded spans (`Span(R)`)

A raw `_ptr` does not know what representation lives at its address, so `_ptr` itself does not *implement* `_Dereferenceable`. Instead, `std/mem` provides parameterized pointer and span `struct`s over a fixed-width representation descriptor `R`:

```chirp
// Sketch: parameterized by a representation descriptor R (e.g. u8, u32, _ptr)
let Ptr(pos R) => struct {
    raw: _ptr,
};

let Span(pos R) => struct {
    base: Ptr(R),
    len: u64,
};
```

Because `struct` *sameness* in Chirp is determined by definition-site origin and components, `Ptr(u32) == Ptr(u32)` and `Ptr(u32) != Ptr(u8)` automatically, with zero runtime overhead in Static Chirp.

### Raw representations vs. Chirp *values*

Linear memory stores **bytes** (fixed-width bit patterns), not arbitrary Chirp *values* (for example, `int` is arbitrary-precision and ordinary `struct`s have no guaranteed byte layout).

This proposal focuses first on **fixed-width representation descriptors** matching C/hardware memory:

- Fixed-width integers: `u8`, `u16`, `u32`, `u64`, `i8`, `i16`, `i32`, `i64`
- Raw pointers: `_ptr` and `optional(_ptr)` (mapping `nothing` ↔ null)
- (Future) floating-point *natures* (`f32`, `f64`) and explicit C-layout `struct` descriptors

Because every bit pattern of `u8`..`u64` and `i8`..`i64` decodes to a valid *value* *belonging* to that integer range *constraint*, reading a `Ptr(u32)` can never yield a *value* outside `u32`.

By contrast, decoding a constrained Chirp *value* (such as `bool`, `char`, or a `struct` with an invariant) from arbitrary memory bytes MUST validate the decoded *value* against its *constraint* (either via an explicit checked decode yielding a union such as `char ∪ DecodeError`, or via an explicit **obligation**). Memory reads MUST NEVER silently introduce a *value* that violates a *constraint*.

## Ontology Expansion: `_Dereferenceable`, `@S`, and `_Writable`

### Relaxing `_Dereferenceable` (mirroring `_Callable`)

In [01_data_model.md](../../spec/01_data_model.md#dereferenceable), `_Dereferenceable` currently requires `deref` to be *pure*, whereas `_Callable` allows `invoke` to be either *pure* or *impure*. This proposal aligns `_Dereferenceable` with `_Callable`:

- **`can_deref`** remains a *pure* *predicate* respecting *sameness*:
  - On `str.Iter` and `SpanIter(R)`: pure bounds check (`pos < end`).
  - On non-null `Ptr(R)`: trivially `true` (liveness, bounds, and alignment are `deref`'s **obligations**).
- **`deref`** MUST be a *callable* that is a *value producer* over every `{self = v}` where `can_deref` yields `true`, and MAY be either *pure* or *impure*:
  - If `deref` is *pure* (e.g. `str.Iter`, future frozen memory views), it retains the **obligation** to respect *sameness*, and `*expr` is a *pure* expression.
  - If `deref` is *impure* (e.g. `Ptr(R)`), `*expr` produces an *external side-effect* (disallowed in *pure* contexts), and `deref`'s `result_space` still supplies a sound *value-range* (e.g. `u32` for `Ptr(u32)`).

### Keeping *dereference sets* (`@S`) *pure*

Because `@S` is a *set* ([01_data_model.md](../../spec/01_data_model.md#dereference-sets)), `v ∈ @S` MUST remain *pure* and timeless so that persistent *bindings* (`let p: @S = ...`) cannot silently become invalid when memory changes:

- A *value* `v` *belongs* to `@S` only if `v`'s *nature* *implements* `_Dereferenceable` with a ***pure*** `deref`, `can_deref(self=v)` yields `true`, and `deref(self=v)` yields a *value* *belonging* to `S`.
- Impure `_Dereferenceable` *values* (such as `Ptr(u32)`) do not satisfy `@S` (or testing `p ∈ @S` yields `false`; see [Open questions](#open-questions)). Instead, pointers are constrained structurally by their pointer *nature* (`Ptr(u32)`), whose `deref` has `result_space` `u32`, never by a volatile snapshot of memory contents.

In a future refinement, a frozen/immutable memory view (where the backing bytes are guaranteed immutable for the view's lifetime) *can* *implement* `_Dereferenceable` with a *pure* `deref`, participating fully in `@S`, `str.Iter`-style iteration, and [06_compiled_runtime.md](../../spec/06_compiled_runtime.md#address-ranges-and-dereferencing).

### Companion *trait*: `_Writable` (`*p = v`)

Writing through a pointer uses a companion built-in *trait* `_Writable`:

- `can_write`: a *pure* *predicate* over `{self = v}` (matching `can_deref` — e.g. `true` for `Ptr(R)`, `cur < end` for `SpanIter(R)`).
- `write`: an *impure* *callable* taking `{self = v, value = val}` where `val` MUST *belong* to the implementation's accepted value *constraint* (e.g. `u32` for `Ptr(u32)`), completing normally without a *value*.

Dereference assignment `*lhs = rhs` is distinct from [path assignment](../../spec/02_exec_model.md#path-assignment-and-compound-assignment):

- `lhs` is evaluated in a value context (it does NOT need to be a `let mut` *binding*; an immutable `let p: Ptr(u32)` can be written through via `*p = 42`).
- `*lhs = rhs` evaluates `lhs`, then `rhs`, verifies `can_write`, and invokes `write` as an *external side-effect*.

## Execution Semantics: Opacity, Volatility, and Ordering

Under [Side-effects and purity](../../spec/02_exec_model.md#side-effects-and-purity):

- **All memory operations are impure:** `alloc`, `free`, `*p` (on `Ptr(R)`), `*p = v`, `read_volatile`, and `write_volatile` each produce an *external side-effect*.
  - A memory read is impure even though it does not modify memory, because its result depends on external memory state rather than solely on its arguments and the *trait registry*.
- **Disallowed in *pure* contexts:** Invoking any memory operation inside a predicate *set*, a `struct` invariant, a dependent result *constraint*, or a *trait* interface factory is an **error**.
- **Conservative default (`*p`, `*p = v`):** Default reads and writes are assumed to alias unknown external state. Without a proof that an allocation is isolated and unescaped, implementations MUST NOT reorder, hoist, merge, or eliminate them across observable operations. Unlike hardware volatility, however, future Static Chirp analyses MAY optimize accesses to provably isolated, unescaped allocations.
- **Explicit hardware volatility (`read_volatile`, `write_volatile`):** For MMIO and hardware registers, explicit volatile primitives MUST execute in strict program order and MUST NOT be eliminated, merged, hoisted, or reordered even when the allocation appears local or unescaped.
- **No persistent pointee narrowing:** Establishing that `*p > 0` narrows the resulting *value* *binding*, never `p` itself. A subsequent `*p` starts fresh with result *constraint* `u32`.
- **Single-thread / external-actor scope:** Opacity and volatility govern compiler ordering relative to single-thread execution and external actors (OS/FFI/MMIO). Cross-thread shared-memory synchronization and tear-free RMW require explicit atomic operations (deferred to `std/work`).

## Validity, Lifetime, and **Obligations**

A read or write of `size` bytes with alignment `align` at `p` requires:

1. **Liveness:** `p` belongs to a live allocation (not freed, not forged unless permitted by host/MMIO **obligations**).
2. **Bounds:** Every byte in `[p, p + size)` lies within that allocation's extent.
3. **Alignment:** `p`'s address is a multiple of `align` (unless using an explicit unaligned access primitive).
4. **Initialization (reads):** The target bytes have been written (or initialized by the host/FFI) prior to reading.

These requirements are modeled as **obligations** on the caller:

- **Dynamic Chirp:** The evaluator tracks allocation provenance, liveness, bounds, and byte initialization (in the spirit of Miri/CHERI). Any observed violation traps immediately.
- **Static Chirp:** The compiler assumes the **obligation** holds for unchecked `Ptr(R)` operations (violation is undefined behavior). Higher-level wrappers (such as bounds-checked `Span(R)` operations) can discharge bounds and alignment checks via Static Chirp proofs or retained runtime checks.

## Sketch of Surface API (`std/mem`)

```chirp
let mem = _import("std/mem");
let opt = _import("std/optional");

let main() {
    let raw: opt.optional(_ptr) = mem.alloc(size=8, align=4);
    if (raw == opt.nothing) {
        _panic("out of memory");
    }
    let p = mem.Ptr(u32)(raw=raw);
    let q = mem.Ptr(u32)(raw=mem.offset(raw, 4));

    *p = 42;
    *q = 99;

    let a: u32 = *p;
    let b: u32 = *q;
    let mmio: u32 = mem.read_volatile(p);

    mem.free(raw);
}
```

For C FFI out-parameters (without introducing `&x` on Chirp *bindings*), `std/mem` can provide a lexically scoped stack-slot combinator:

```chirp
let code: i32 = mem.with_slot(i32, fn(pos out: mem.Ptr(i32)) => do {
    c_lib.get_status(out.raw);
    *out
});
```

## Explicitly Deferred

- **Escape analysis & non-volatile optimization:** Proving allocation isolation in Static Chirp to optimize default `*p` / `*p = v` accesses into registers.
- **Pure encapsulation of local allocations:** A scoped region or purity **obligation** mechanism allowing a *pure* Chirp function to allocate a temporary scratch buffer internally without leaking it (analogous to local `let mut` *bindings*).
- **Frozen / immutable memory views:** Converting an owned or isolated `Span(R)` into an immutable view whose `_Dereferenceable.deref` is *pure* (and therefore usable with `@S`).
- **Chirp-value heap cells (`Cell(C)`):** Mutable reference cells holding arbitrary Chirp *values* constrained to a *set* `C` (where `write` enforces `v ∈ C` so `*cell` still guarantees `∈ C`).
- **C `struct` layout descriptors:** `sizeof`, `alignof`, and field-offset calculation for direct C-ABI struct reads/writes.
- **Atomics and concurrency:** Memory orderings, atomic RMW operations, and cross-thread visibility (`std/work`).
- **Stack address-taking (`&x`):** Intentionally excluded to preserve *binding* non-aliasing.

## Open Questions

1. **Behavior of `p ∈ @S` on impure `_Dereferenceable`:** Should `p ∈ @S` yield `false` when `p`'s `deref` is impure, or be an **error**? Yielding `false` keeps `@S` total over `_any` (consistent with every other *set* in Chirp), while an **error** catches accidental misuse earlier.
2. **Allocator interface:** Should `std/mem` expose global `alloc`/`free` directly, or parameterize allocation through an allocator *record*/*trait* from the start?
3. **Uninitialized reads:** Should reading uninitialized heap memory always be an **obligation** violation (trapping in Dynamic Chirp), or should `alloc` zero-initialize by default with a separate `alloc_uninit`?
4. **Integer-to-pointer conversions:** What conversions (if any) should exist from `u64`/`usize` to `_ptr` (e.g. for MMIO base addresses), and how should they interact with Dynamic Chirp provenance?
5. **Chirp-value cells vs. raw bytes:** Should mutable `Cell(C)` for arbitrary Chirp *values* live in a separate proposal, or alongside raw byte memory here?

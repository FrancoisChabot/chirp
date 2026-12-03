# Foreign Function Interface (`format="ffi"`) — Remaining Work

Status — Draft (Phase 1 landed).

Phase 1 (`_import(key, format="ffi")`, `chirp-ffi/v1` manifests with `abi: "chirp"`, `hybrid`/`static_only`/`dynamic_only` dynamic behavior, provisional `include/chirp_abi.h`, and statically linked `libchirp_std` backing `std/io.read_file`) is implemented in `src/ffi/`. This document tracks the remaining FFI work.

## Remaining v0.2 work (`abi: "chirp"` and `libchirp_std`)

### Additional host stdlib modules
- Implement `std/fs`, `std/process`, and `std/time` behind `libchirp_std` and bundled `std/*.ffi.json` manifests (following the [baseline stdlib sketch](../post-v0.2/baseline_stdlib.md)).
- Iterate on the provisional `include/chirp_abi.h` / `ChirpCtx` surface as those modules exercise it (for example, adding raw code-point string accessors or additional descriptors if needed).
- Promote the settled `format="ffi"` import protocol, execution modes, purity/termination **obligations**, and `chirp-ffi/v1` manifest rules into `docs/spec/`.

### Optional dynamic `libchirp_std` distribution
- Today `libchirp_std` is statically linked into the `chirp` binary (with `CHIRP_STD_LIB` available for dynamic override). If standalone dynamic distribution of `libchirp_std` becomes desirable later, define the workspace `cdylib` build, sibling-directory lookup, and `cargo install` / packaging story.

## Static Chirp (compiled runtime) integration

Once Static Chirp compilation lands, FFI manifests must be lowered according to each symbol's `mode`:

| Mode | Static Chirp behavior |
|---|---|
| `"hybrid"` | Link `library.name` into the compiled binary and emit native calls |
| `"static_only"` | Link `library.name` into the compiled binary and emit native calls |
| `"dynamic_only"` | **Error** if reachable at runtime |

- Declared `"pure": true` and `"terminating": true` **obligations** are assumed to hold in Static Chirp (violation is undefined behavior).

## Phase 2: Normalized C ABI (`abi: "c"`) and `chirp bindgen`

Long-term, Chirp normalizes on the C ABI so unmodified C libraries work with zero glue code.

### 1-to-1 C ↔ Chirp mapping

A C declaration maps directly to a Chirp `_Callable`:

```c
short foo(int x);
```

becomes equivalent to:

```chirp
let foo(pos x: i32): i16 => ...;
```

so a caller can immediately write:

```chirp
let foolib = _import("./foolib.ffi.json", format="ffi");
let y = foolib.foo(3);
```

and optionally layer tighter Chirp *constraints* inline or in a thin wrapper module.

Planned C-ABI representation descriptors (`"repr"`):

- **Scalars**: `"void"`, `"bool"`, `"i8"`, `"i16"`, `"i32"`, `"i64"`, `"u8"`, `"u16"`, `"u32"`, `"u64"`, `"isize"`, `"usize"` (mapping to Chirp's exact integer range *constraints*).
- **Strings**: `"c_str"` (`string` constrained to NUL-free UTF-8 ↔ `const char*`).
- **Deferred until language prerequisites land**:
  - `"f32"`, `"f64"` (once Chirp adds real/floating-point *natures*).
  - `"ptr"` / opaque handles (once Static Chirp's pointer/address-range model is specified).
  - C struct layouts (`"struct"` with alignment/field offsets) and C function-pointer callbacks.

In Dynamic Chirp, `abi: "c"` dispatches dynamically via `libffi` (or an equivalent ABI call stub); in Static Chirp, the compiler emits direct native calls and passes `library.name` to the linker.

### `chirp bindgen` CLI

A `chirp bindgen` subcommand will generate a `chirp-ffi/v1` (`abi: "c"`) JSON manifest directly from a C header (and optional `.so`/`.dylib`/`.dll` to verify exported symbols):

```bash
chirp bindgen --header foo.h --lib foo --out foolib.ffi.json
```

Because the manifest is plain JSON, regenerating bindings on upstream library updates produces clean, reviewable diffs without touching hand-written Chirp wrapper modules.

## Explicitly deferred

- **Multi-threaded FFI & cross-thread Chirp callbacks** (`std/work`): Deferred until the evaluator's thread-isolation model is specified.
- **Unwinding across FFI boundaries**: Foreign functions MUST NOT unwind into the Chirp runtime; panics/errors cross via `ChirpStatus`.
- **Sandboxing / capability policies**: Restricting which paths or libraries untrusted scripts may load via `format="ffi"` is deferred to a dedicated security/capability proposal.

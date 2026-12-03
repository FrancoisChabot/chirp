# Foreign Function Interface (`format="ffi"`)

Status — Draft.

Introduce a declarative Foreign Function Interface loaded via `_import(key, format="ffi")` that unifies interpreter-time dynamic loading, static-only link stubs, and hybrid runtime libraries, and moves host/OS standard-library support out of `__chirp_boot` into a dynamically loaded `libchirp_std` library.

## Motivation

Today, every host-facing standard-library operation (`std/io`, `std/sys`) is hardwired into `__chirp_boot` inside the interpreter binary (`NativeId` variants, `resolve_boot_intrinsic`, `native.rs`, `03_stdlib_support.chirp`). Scaling to the [conformance runner design target](../design_targets/test_conformance.chirp) (`std/fs`, `std/process`, `std/time`) through `__chirp_boot` would couple every OS syscall to the interpreter core and still leave user code without a way to call native libraries.

At the same time, Chirp has two execution models — Dynamic Chirp (and compile-time staging) versus Static Chirp (ahead-of-time compilation) — that place distinct demands on foreign symbols:

- **Headless / cross-target builds**: A program referencing a platform-specific or graphics library (e.g. Vulkan, SDL, Win32) MUST still stage and compile on a headless CI host where that library is absent or cannot execute.
- **Friction-free C consumption**: Long-term, calling an auto-generated C binding MUST read naturally (`let foo = _import("./foolib.ffi.json", format="ffi"); foo.bar(3)`) with a direct 1-to-1 mapping from C declarations to Chirp *constraints* and positional parameters, leaving tighter userland *constraints* optional.
- **No pointer/allocator blocker for v0.2**: Chirp v0.2 does not yet specify raw pointers, floating-point *natures*, or C struct memory layout, yet `std/fs` and `std/process` need to pass and return value-semantic Chirp `string`, `_seq`, and `_record` *values* now.

This proposal defines a single JSON manifest format and `_import(..., format="ffi")` protocol supporting two ABIs:

- **Phase 1 (`abi: "chirp"`)**: A single-threaded Chirp-value C API (`chirp_abi.h`) used by `libchirp_std` and native Chirp extensions immediately in v0.2.
- **Phase 2 (`abi: "c"`)**: Direct 1-to-1 C-ABI calls (`libffi` in Dynamic Chirp, direct symbol linking in Static Chirp) and a `chirp bindgen` CLI to generate manifests from C headers and shared libraries.

## Importing an FFI manifest

`_import(pos key: string, format: string = "chirp")` gains a new format `"ffi"`:

```chirp
let raw_fs = _import("./fs.ffi.json", format="ffi");
let res = raw_fs.read_text("hello.txt");
```

- **Path resolution**: Relative keys (`./...`, `../...`) resolve against the importing module's directory, matching `format="chirp"`. Built-in standard-library manifests (`std/...`) resolve against the interpreter's bundled/sibling runtime directory.
- **Caching**: Imports are cached per canonical manifest path, just like Chirp modules.
- **Exported *value***: `_import(key, format="ffi")` yields a plain `_record` whose fields are the manifest's declared symbols (each a first-class `_Callable` *value*).
- **Restrictions**: Symbol names MUST be valid Chirp identifiers and MUST NOT begin with `_` (except in privileged `std/` manifests). Missing manifests, malformed JSON, schema violations, or missing required libraries (for non-`static_only` modes) are an **error**.

## Execution modes: `hybrid`, `static_only`, and `dynamic_only`

Every FFI manifest declares a default `mode` (defaulting to `"hybrid"`), overridable per symbol:

| Mode | Dynamic Chirp / Staging | Static Chirp (compiled runtime) | Typical use |
|---|---|---|---|
| `"hybrid"` | Dynamically loaded and callable | Linked into compiled binary | `libchirp_std`, portable C libs |
| `"static_only"` | Stubbed `_Callable`; traps on `invoke` | Linked into compiled binary | Graphics/GPU/OS-specific target libs |
| `"dynamic_only"` | Dynamically loaded and callable | **Error** if reachable at runtime | Staging-only codegen / build helpers |

### Stubbing semantics for `static_only`

A `static_only` symbol does NOT attempt to open or resolve its shared library during Dynamic Chirp execution or staging. Instead, `_import(..., format="ffi")` materializes a first-class `_Callable` *value* whose `_Callable` *interface* operations work normally:

- `param_space`, `param_defaults` (`_empty_record`), `param_order`, and `result_space` all reflect the manifest declaration.
- The callable can be inspected, stored in records/structs, passed to higher-order combinators or `std/cli`, checked against *signatures*, and wrapped in Chirp functions.
- Actually invoking `invoke` during Dynamic Chirp or staging is an **error** (`cannot invoke static_only FFI symbol ... during dynamic execution`).

This allows a Chirp application to stage, verify *constraints*, and emit compiled artifacts on a headless CI machine without the target dynamic library installed.

## Purity, termination, and obligations

Foreign code cannot be inspected by Chirp's analyzer, so every FFI symbol obeys conservative defaults:

- `pure` defaults to `false` (assumed to have *external side-effects*). Calling an impure FFI symbol from a *pure* context (predicate *sets*, struct invariants, trait factories) is an **error**.
- `terminating` defaults to `false`.
- Setting `"pure": true` or `"terminating": true` in a manifest is an explicit **obligation** on the foreign implementation:
  - In Dynamic Chirp, the interpreter treats the symbol as *pure*/*terminating* for analysis and traps if an observable violation is detected (such as a result failing its declared *constraint*).
  - In Static Chirp, the compiler assumes the **obligation** holds; violation is undefined behavior.
- Foreign result *constraints* are always enforced on return in Dynamic Chirp (a value outside the declared *constraint* is an **error**).

## Manifest format (`chirp-ffi/v1`)

An FFI manifest is a UTF-8 JSON document:

```json
{
  "schema": "chirp-ffi/v1",
  "abi": "chirp",
  "mode": "hybrid",
  "library": {
    "name": "chirp_std",
    "linux": "libchirp_std.so",
    "macos": "libchirp_std.dylib",
    "windows": "chirp_std.dll"
  },
  "symbols": [
    {
      "name": "read_text",
      "symbol": "chirp_std_fs_read_text",
      "params": [
        { "name": "path", "constraint": "string" }
      ],
      "result": "record",
      "pure": false,
      "terminating": false
    }
  ]
}
```

### Top-level fields
- `schema` (required): `"chirp-ffi/v1"`.
- `abi` (required): `"chirp"` (Phase 1) or `"c"` (Phase 2).
- `mode` (optional, default `"hybrid"`): `"hybrid"`, `"static_only"`, or `"dynamic_only"`.
- `library` (required):
  - `name`: logical link name (used by Static Chirp's linker, e.g. `-lfoo`).
  - Optional per-OS dynamic library filenames or relative paths (`linux`, `macos`, `windows`) resolved relative to the manifest directory first, then standard OS library search paths.
- `symbols` (required): array of symbol descriptors.

### Symbol descriptor fields
- `name` (required): field name on the imported Chirp `_record`.
- `symbol` (optional, defaults to `name`): exported C symbol name in the shared/static library.
- `mode` (optional, defaults to manifest `mode`): `"hybrid"`, `"static_only"`, or `"dynamic_only"`.
- `params` (required): ordered list of parameter descriptors. Every parameter is included in `param_order` in declaration order, so callers may use either positional (`lib.foo(3)`) or named (`lib.foo(x=3)`) arguments.
- `result` (required): result descriptor (or `"void"` for procedures that yield no value).
- `pure` (optional, default `false`): boolean purity **obligation**.
- `terminating` (optional, default `false`): boolean termination **obligation**.

## Phase 1: Single-threaded Chirp-value ABI (`abi: "chirp"`)

Phase 1 provides a minimal, single-threaded C ABI (`chirp_abi.h`) so `libchirp_std` and user native libraries can construct and inspect Chirp *values* without waiting for raw pointers or manual memory management in Chirp.

### Parameter & result descriptors (`abi: "chirp"`)

Each parameter has `{ "name": "<ident>", "constraint": "<descriptor>" }`, and `result` is a `"<descriptor>"` (or `"void"`):

| Descriptor | Chirp *constraint* |
|---|---|
| `"any"` | `_any` |
| `"bool"` | `bool` |
| `"int"` | `int` |
| `"i8"`, `"i16"`, `"i32"`, `"i64"` | `i8`, `i16`, `i32`, `i64` |
| `"u8"`, `"u16"`, `"u32"`, `"u64"` | `u8`, `u16`, `u32`, `u64` |
| `"char"` | `char` |
| `"string"` | `string` |
| `"seq"` | `_seq` |
| `"seq_of_string"` | `_seq_of(string)` |
| `"record"` | `_record` |
| `"void"` (result only) | procedure (yields no value) |

Tighter *constraints* (such as `optional(string)`, `string ∪ IoError`, or struct invariants) are applied in the thin `.chirp` wrapper module (e.g. `lib/chirp/std/fs.chirp`) around the raw FFI import.

### C entry-point signature (`chirp_abi.h`)

Every `abi: "chirp"` symbol exports the uniform C signature:

```c
typedef struct ChirpCtx ChirpCtx;
typedef uint64_t ChirpVal; // opaque handle scoped to the current FFI call

typedef enum {
    CHIRP_OK        = 0, // normal return (result written to *out if non-void)
    CHIRP_NO_VALUE  = 1, // normal procedure completion (void)
    CHIRP_ERROR     = 2, // trap as Chirp error (message set via chirp_set_error)
    CHIRP_PANIC     = 3, // trap as Chirp panic (message set via chirp_set_error)
} ChirpStatus;

typedef ChirpStatus (*ChirpFfiFn)(
    ChirpCtx* ctx,
    size_t argc,
    const ChirpVal* argv,
    ChirpVal* out
);
```

### Host API table (`ChirpCtx`)

The interpreter passes `ChirpCtx*` (containing a versioned function-pointer vtable) so native libraries do not need to link back against the interpreter binary:

- **Constructors**: `make_bool`, `make_i64`, `make_u64`, `make_int_decimal`, `make_char`, `make_string_utf8`, `make_seq`, `make_record`.
- **Accessors**: `as_bool`, `as_i64`, `as_u64`, `as_int_decimal`, `as_char`, `as_string_utf8`, `seq_len`, `seq_get`, `record_get`.
- **Diagnostics**: `set_error(ctx, utf8_ptr, len)` to attach a diagnostic message for `CHIRP_ERROR` / `CHIRP_PANIC`.
- **Handle lifetime**: All `ChirpVal` handles passed in `argv` or created through `ctx` are arena-scoped to the duration of the single `ChirpFfiFn` call and automatically released on return; native code MUST NOT retain `ChirpVal` handles or `ChirpCtx*` across calls or send them to other threads.

### Migrating host stdlib support to `libchirp_std`

With Phase 1 in place:

- **Stays in `__chirp_boot`**: Core data-model and meta-programming primitives that operate on evaluator/compiler internals (`_same`, `_nature`, `_make_struct`, `_make_enum`, `_make_trait`, `_seal_trait`, `_exclude`, `_record_*`, `_shape_fields`, `_seq_len`, `_seq_of`, `_seq_push`, `_seq_concat`, `_seq_slice`, `_str_len`, `_str_slice`, arithmetic, and test-harness intrinsics).
- **Moves to `libchirp_std` (loaded via `format="ffi"`)**: Host/OS services — starting with new modules `std/fs`, `std/process`, and `std/time`, and migrating `std/io` and `std/sys` (retaining interpreter I/O capture hooks where test mode intercepts `stdout`/`stderr`/`stdin`/`args`).

The interpreter resolves `libchirp_std` from its sibling runtime directory (or `CHIRP_STD_LIB` override) using the exact same `dlopen`/`LoadLibrary` loader as user FFI libraries.

## Phase 2 (Sketch): Normalized C ABI (`abi: "c"`) and `chirp bindgen`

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

### `chirp bindgen` CLI (Future)

A `chirp bindgen` subcommand will generate a `chirp-ffi/v1` (`abi: "c"`) JSON manifest directly from a C header (and optional `.so`/`.dylib`/`.dll` to verify exported symbols):

```bash
chirp bindgen --header foo.h --lib foo --out foolib.ffi.json
```

Because the manifest is plain JSON, regenerating bindings on upstream library updates produces clean, reviewable diffs without touching hand-written Chirp wrapper modules.

## Explicitly deferred

- **Multi-threaded FFI & cross-thread Chirp callbacks** (`std/work`): Deferred until the evaluator's thread-isolation model is specified.
- **Unwinding across FFI boundaries**: Foreign functions MUST NOT unwind into the Chirp runtime; panics/errors cross via `ChirpStatus`.
- **Sandboxing / capability policies**: Restricting which paths or libraries untrusted scripts may load via `format="ffi"` is deferred to a dedicated security/capability proposal.

# Minimal host stdlib for v0.1 (`std/sys` and `std/io`)

Status — Draft.

Target — v0.1.

Add two small, high-impact host modules—`std/sys` (command-line arguments and process exit) and `std/io` (standard streams and whole-file text reading)—backed by interpreter intrinsics behind a clean public surface API. This lets v0.1 programs act as real command-line scripts and file-processing tools without waiting for FFI, allocators, or OS handle lifetimes.

## Motivation

Today, a Chirp program can only read `stdin` and write `stdout` through temporary bootstrap bindings (`_print`, `_write`, `_input` in [99_dev_compromises.chirp](../../../lib/chirp/boot/99_dev_compromises.chirp)). Adding:

- `std/sys`: access to script arguments and clean process exit with a status code, and
- `std/io`: standard output/error/input plus whole-file text reading

is the smallest surface area that unlocks practical CLI scripts and runnable examples in v0.1 while keeping the public API independent of whether it is backed by interpreter intrinsics (v0.1), FFI, or a compiled runtime.

## Module layout and separation of concerns

1. **`std/sys` — current process and host runtime**:
   - Owns operations about the running program itself: `args` and `exit` in v0.1 (and a natural future home for `env`, `cwd`, `platform`).
   - **Deliberately excludes subprocess invocation.** Spawning and capturing child processes belongs in a separate post-v0.1 module (e.g., `std/exec` or `std/subprocess`) rather than sharing a module with self-process controls.
2. **`std/io` — standard streams and whole-file text reading**:
   - Replaces direct reliance on `_print`, `_write`, and `_input` with `print`, `println`, `eprint`, `eprintln`, `read_line`, and `read_stdin`.
   - Provides whole-file text reading (`read_file`) without exposing open file handles or RAII lifetimes.
   - Richer filesystem operations (`write_file`, directory traversal, scoped temp files) remain post-v0.1 (e.g., in `std/fs`).

## Public surface API

### `std/sys`

```chirp
// lib/chirp/std/sys.chirp

// Returns the arguments forwarded to the script (everything after `--`).
let pub args(): _seq_of(string) => ...;

// Terminates execution cleanly with the given exit status code.
// Diverges (empty result space `{}`).
let pub exit(pos code: u8 = 0) => ...;
```

Notes:
- `args()` returns a `_seq` of `string` containing only the arguments passed after `--` (see [CLI argument forwarding](#cli-argument-forwarding)). Returning user arguments only keeps `<file>` and `-e <code>` invocations uniform.
- `exit(code)` defaults `code` to `0` and constrains it to `u8` (`0..=255`), matching POSIX exit status width without silent truncation.
- `exit(code)` has an empty *value-range* `{}` (it never completes normally), so it can appear directly inside a `match` or `if` branch without widening the surrounding expression's *constraint*.

### `std/io`

```chirp
// lib/chirp/std/io.chirp

// Closed nominal error struct for I/O failures.
let pub IoError = struct {
    error: string,
};

let pub ReadResult = string ∪ IoError;

// Standard output and error streams.
let pub print(pos v) { ... }       // writes display form of v to stdout (no newline)
let pub println(pos v = "") { ... } // writes display form of v + '\n' to stdout
let pub eprint(pos v) { ... }      // writes display form of v to stderr (no newline)
let pub eprintln(pos v = "") { ... } // writes display form of v + '\n' to stderr

// Standard input.
let pub read_line(): string => ...;  // reads one line from stdin (without trailing newline)
let pub read_stdin(): string => ...; // reads all remaining UTF-8 text from stdin

// Whole-file UTF-8 text reading.
let pub read_file(pos path: string): ReadResult => ...;
```

Notes:
- `read_file(path)` reads the file at `path` as UTF-8 text and returns either the file's contents (`string`) on success or `IoError(error=<diagnostic message>)` on failure (missing file, permission denied, invalid UTF-8, etc.).
- Existing bootstrap bindings `_print`, `_write`, and `_input` in [99_dev_compromises.chirp](../../../lib/chirp/boot/99_dev_compromises.chirp) remain intact in v0.1 for backward compatibility with existing conformance tests, and can be deprecated once tests migrate to `std/io`.

### Example usage

```chirp
let io = _import("std/io");
let sys = _import("std/sys");

let argv = sys.args();
if (_seq_len(argv) != 1) {
    io.eprintln("usage: chirp cat.chirp -- <path>");
    sys.exit(2);
}

let text = match (io.read_file(argv[0])) {
    string => ..., // or bind `let res = io.read_file(argv[0]);` and match `res`
    io.IoError => do {
        io.eprintln("failed to read file");
        sys.exit(1);
    },
};
```

Or binding first to inspect `res.error`:

```chirp
let res = io.read_file(argv[0]);
let text: string = match (res) {
    string => res,
    io.IoError => do {
        io.eprintln(res.error);
        sys.exit(1);
    },
};
io.print(text);
```

## Error representation and Static Chirp erasure

A key requirement for any fallible stdlib return convention is that **Static Chirp must be able to erase it to a compact, zero-boxing runtime representation**.

### Why bare open `_record` unions fall short

Returning plain record literals (`{ value = s }` vs. `{ error = msg }`) under an open shape union `has { value: string } ∪ has { error: string }` has two erasure problems:

1. **Non-disjointness**: A plain `_record` can carry both `value` and `error` simultaneously, so the two `has` shapes overlap.
2. **Openness**: A `has` shape permits arbitrary extra fields, which in general forces either a boxed/dynamic record representation or whole-program escape analysis to recover a closed layout.

### Why `string ∪ IoError` (and closed structs generally) erase cleanly

`ReadResult = string ∪ IoError` avoids both problems:

1. **Statically disjoint *natures***: `string` is a built-in *nature* and `IoError` is a distinct closed `struct` *nature*. Static Chirp knows `string ∩ IoError` is empty without inspecting any runtime fields.
2. **Closed layouts**: Both `string` and `IoError` (`struct { error: string }`) have fixed, known representations with no extra fields and no dynamic label tables.
3. **Compact tagged-union lowering**: Static Chirp can lower `string ∪ IoError` directly to a 1-bit tagged union `{ tag: u1, payload: string }`—one discriminant bit plus an inline `string` header, with zero heap boxing and zero label lookup.
4. **Zero-cost structural matching**: Because a `struct` *belongs* to any `has` *shape* satisfied by its slots (`IoError ⊆ has { error: string }`), a caller may match on either `io.IoError` or `has { error: string }`. Knowing the subject's *constraint* is `string ∪ IoError`, Static Chirp compiles both tests to the exact same 1-bit tag check.
5. **No wrapper on the happy path**: When `res` is narrowed to `string`, it is already the raw `string` *value* (paralleling flat optionality in [nothing.md](../post-v0.1/nothing.md)).

> [!Note]
> For future generic fallible APIs where the success *constraint* `T` may itself overlap with the error *nature* (e.g., `T = _any`), wrapping both arms in distinct closed structs (`Ok = struct { value: T }` and `Err = struct { error: E }`) preserves the exact same Static Chirp erasure properties: two statically disjoint closed *natures*, lowered to a compact tagged union while still satisfying `has { value: T }` and `has { error: E }`.

## Interpreter and CLI integration

### CLI argument forwarding

Everything after `--` on the `chirp` command line is forwarded to the script as `EngineConfig.args: Vec<String>`:

```text
chirp [OPTIONS] <file> [-- <arg>...]
chirp [OPTIONS] -e <code> [-- <arg>...]
```

- Without `--`, `EngineConfig.args` is empty (and unexpected positional arguments after `<file>` continue to be rejected as CLI usage errors).
- `chirp` options are parsed only before `--`; flags appearing after `--` (such as `--help` or `-v`) are passed verbatim to the script.
- Storing `args` on `EngineConfig` makes `std/sys.args()` directly testable in unit tests and harness runs without spawning a subprocess.

### Clean `exit` unwinding

`_sys_exit` MUST NOT call `std::process::exit` directly inside the intrinsic:

- Introduce a dedicated control-flow signal (`Signal::Exit(u8)`) in `Evaluator` (distinct from `Signal::Trap`, `Return`, `Break`, and `Continue`).
- `Signal::Exit(code)` unwinds cleanly out of evaluation, returning a dedicated exit outcome to the caller (`Engine::run_file_phased` / `eval_source_phased`).
- In `src/main.rs`, an exit outcome flushes any `--run-report` (recording the exit outcome) and then exits the host process with `code`.
- In embedded callers and Rust tests, `Engine` returns the exit code without killing the test runner process.
- `sys.exit` is **not** a trap (**error** or **panic**): `sys.exit(0)` is a normal requested exit, and `sys.exit(non_zero)` exits with that status without printing a Chirp trap diagnostic or stack trace.

### Intrinsic plumbing and purity

- `_import(key=..., format="__chirp_boot")` remains restricted to `lib/chirp/boot/`.
- Bootstrap intrinsics present specifically to support the standard library (`_sys_args`, `_sys_exit`, `_io_eprint`, `_io_eprintln`, `_io_read_line`, `_io_read_stdin`, `_io_read_file`, etc.) all go in a dedicated `lib/chirp/boot/03_stdlib_support.chirp` bootstrap stage (see [bootstrap_stages.md](bootstrap_stages.md)), keeping `00_fundamental.chirp` focused on core language primitives and `99_dev_compromises.chirp` limited to legacy dev bindings. `lib/chirp/std/sys.chirp` and `lib/chirp/std/io.chirp` wrap those intrinsics in their public APIs.
- All new intrinsics are **impure**:
  - Calling them inside a set predicate (`belongs`, `belongs_range`), a `mutual` Phase 1 formation context, or any other pure-only context traps with an **error**.
  - `_is_pure` evaluates to `false` for all of them.
- `IoHandler` in Rust gains `eprint` / `eprintln` (stderr) and `read_all` (stdin) hooks alongside existing `print` / `write` / `input`, so tests can capture `stderr` and inject `stdin` cleanly.

## Out of scope for v0.1

- Subprocess execution (`std/exec` / `std/subprocess`).
- File writing, mutation, directory traversal, or scoped temporary files (`std/fs`).
- Environment variables (`env`), working directory (`cwd`), or OS/platform queries.
- Open file handles, streaming/buffered I/O, or binary byte buffers (`std/bytes`).
- FFI-backed implementations (the intrinsic backing is an internal detail behind `std/sys` and `std/io`).

## Open questions

1. **`read_file` vs. `read_text` naming**: `read_file` reads naturally under `std/io`; if a `std/fs` module is introduced later, decide whether `std/io.read_file` stays as an alias/re-export or whether `std/io` should use `read_text` from day one.
2. **Conformance test injection for `args`**: Decide whether `05_testing.chirp` needs an `_inject_args(...)` directive in v0.1, or whether CLI/Rust integration tests for `-- <args>` are sufficient for v0.1.

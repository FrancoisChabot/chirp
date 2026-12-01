# Minimal `std/io` module for v0.1

Status — READY.

Target — v0.1.

Add a small `std/io` module providing standard stream I/O (`print`, `write`, `read_line`, `read_stdin`) and whole-file UTF-8 text reading (`read_file`), backed by interpreter intrinsics in [03_stdlib_support.chirp](../../../lib/chirp/boot/03_stdlib_support.chirp).

## Motivation

Today, a Chirp program can only read `stdin` and write `stdout` through temporary bootstrap bindings (`_print`, `_write`, `_input` in [99_dev_compromises.chirp](../../../lib/chirp/boot/99_dev_compromises.chirp)), with no `stderr` output and no way to read files. Adding `std/io` gives v0.1 programs a clean, idiomatic I/O surface without exposing open file handles, RAII lifetimes, or FFI details.

## Scope and separation of concerns

- Provides standard output, standard error, and standard input helpers (`print`, `write`, `read_line`, `read_stdin`), routing output via `to=` (`stdout` by default, or `stderr`).
- Provides whole-file UTF-8 text reading (`read_file`) as a one-shot, value-returning operation (no open file handles).
- Richer filesystem operations (`write_file`, directory traversal, scoped temp files) remain post-v0.1 (e.g., in `std/fs`).
- Existing bootstrap bindings `_print`, `_write`, and `_input` in [99_dev_compromises.chirp](../../../lib/chirp/boot/99_dev_compromises.chirp) remain intact in v0.1 for backward compatibility with existing conformance tests, and can be deprecated once tests migrate to `std/io`.

## Public surface API

```chirp
// lib/chirp/std/io.chirp

// Closed nominal error struct for I/O failures.
let pub IoError = struct {
    error: string,
};

let pub ReadResult = string ∪ IoError;

// Standard output destinations.
let pub Output = enum {
    stdout,
    stderr,
};

let pub stdout = Output.stdout;
let pub stderr = Output.stderr;

// Standard output and error streams.
let pub print(pos v, to: Output = stdout) { ... }  // writes display form of v + '\n'
let pub write(pos v, to: Output = stdout) { ... }  // writes display form of v (no newline)

// Standard input.
let pub read_line(): string => ...;   // reads one line from stdin (without trailing newline)
let pub read_stdin(): string => ...;  // reads all remaining UTF-8 text from stdin

// Whole-file UTF-8 text reading.
let pub read_file(pos path: string): ReadResult => ...;
```

Notes:
- `print` writes with a trailing newline and `write` writes raw without a newline, matching the existing `_print` / `_write` convention. Both default to `to = stdout` and accept `to = stderr`.
- Exporting `stdout` and `stderr` as values (backed by `Output` in v0.1) keeps call sites like `io.print(msg, to=io.stderr)` forward-compatible if `to:` later widens to a `Writer` trait.
- `read_file(path)` reads the file at `path` as UTF-8 text and returns either the file's contents (`string`) on success or `IoError(error=<diagnostic message>)` on failure (missing file, permission denied, invalid UTF-8, etc.).

### Example usage

```chirp
let io = _import("std/io");
let sys = _import("std/sys");

let res = io.read_file("notes.txt");
let text: string = match (res) {
    string => res,
    io.IoError => do {
        io.print(res.error, to=io.stderr);
        sys.exit(1);
    },
};
io.write(text);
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

## Interpreter integration

### Intrinsic plumbing and purity

- `_import(key=..., format="__chirp_boot")` remains restricted to `lib/chirp/boot/`.
- Raw `_`-prefixed intrinsics (`_io_eprint`, `_io_ewrite`, `_io_read_line`, `_io_read_stdin`, `_io_read_file`, alongside `_io_print` / `_io_write` or existing `_print`/`_write`) live in `lib/chirp/boot/03_stdlib_support.chirp` and are wrapped by `lib/chirp/std/io.chirp`.
- All new intrinsics are **impure**:
  - Calling them inside a set predicate (`belongs`, `belongs_range`), a `mutual` Phase 1 formation context, or any other pure-only context traps with an **error**.
  - `_is_pure` evaluates to `false` for all of them.
- `IoHandler` in Rust gains `eprint` / `ewrite` (stderr) and `read_all` (stdin) hooks alongside existing `print` / `write` / `input`, so tests can capture `stderr` and inject `stdin` cleanly.

## Out of scope for v0.1

- File writing, mutation, directory traversal, or scoped temporary files (`std/fs`).
- Open file handles, streaming/buffered I/O, or binary byte buffers (`std/bytes`).
- FFI-backed implementations (the intrinsic backing is an internal detail behind `std/io`).

## Open questions

1. **`read_file` vs. `read_text` naming**: `read_file` reads naturally under `std/io`; if a `std/fs` module is introduced later, decide whether `std/io.read_file` stays as an alias/re-export or whether `std/io` should use `read_text` from day one.

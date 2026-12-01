# Minimal `std/sys` module for v0.1

Status — Draft.

Target — v0.1.

Add a small `std/sys` module providing command-line argument access (`args`) and clean process termination (`exit`), backed by interpreter intrinsics in `03_stdlib_support.chirp` (see [bootstrap_stages.md](bootstrap_stages.md)).

## Motivation

Today, a Chirp script has no way to inspect command-line arguments or exit with a specific status code without triggering a trap (`_panic`). Exposing `args` and `exit` behind a clean `std/sys` surface API unlocks real CLI scripts in v0.1 while remaining decoupled from future FFI or compiled-runtime implementations.

## Scope and separation of concerns

- `std/sys` owns operations about the **current process and host runtime**: `args` and `exit` in v0.1 (and a natural future home for `env`, `cwd`, and `platform`).
- **Subprocess invocation is deliberately excluded.** Spawning and capturing child processes belongs in a separate post-v0.1 module (e.g., `std/exec` or `std/subprocess`) rather than sharing a module with self-process controls.

## Public surface API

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

### Example usage

```chirp
let io = _import("std/io");
let sys = _import("std/sys");

let argv = sys.args();
if (_seq_len(argv) != 1) {
    io.eprintln("usage: chirp greet.chirp -- <name>");
    sys.exit(2);
}

io.println("hello, " + argv[0]);
```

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
- Raw `_`-prefixed intrinsics (`_sys_args`, `_sys_exit`) live in `lib/chirp/boot/03_stdlib_support.chirp` and are wrapped by `lib/chirp/std/sys.chirp`.
- Both intrinsics are **impure**:
  - Calling them inside a set predicate (`belongs`, `belongs_range`), a `mutual` Phase 1 formation context, or any other pure-only context traps with an **error**.
  - `_is_pure` evaluates to `false` for both.

## Out of scope for v0.1

- Subprocess execution (`std/exec` / `std/subprocess`).
- Environment variables (`env`), working directory (`cwd`), or OS/platform queries.
- FFI-backed implementations (the intrinsic backing is an internal detail behind `std/sys`).

## Open questions

1. **Conformance test injection for `args`**: Decide whether `05_testing.chirp` needs an `_inject_args(...)` directive in v0.1, or whether CLI and Rust integration tests for `-- <args>` are sufficient for v0.1.

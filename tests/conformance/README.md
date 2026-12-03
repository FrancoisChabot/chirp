# Chirp Conformance Test Suite

Each `.chirp` file in this directory (except helper modules under `fixtures/`) is an end-to-end conformance test executed against the standard `lib/chirp/boot/` bootstrap environment.

## Running the Suite

Run via Cargo (which builds `chirp` and invokes the runner automatically):

```bash
cargo test
```

Or invoke [scripts/test_conformance.chirp](../../scripts/test_conformance.chirp) directly:

```bash
target/debug/chirp scripts/test_conformance.chirp -- target/debug/chirp
```

## Harness Directives (`lib/chirp/boot/05_testing.chirp`)

All seven directives are ordinary `pub final` bindings in the bootstrapped environment. Outside `--test` mode they still validate their arguments against their parameter spaces and complete without a value; under `--test` they record expectations or check runtime assertions:

- `_expect(cond: bool)` — increments the expectation check count and raises an `expectation_failure` trap if `cond` is `false`. Passing a non-Boolean fails parameter admission as a language **error**.
- `_expect_stdout(text: string)` — appends `text` to the exact expected `stdout`. When never called, `stdout` is unconstrained.
- `_expect_stderr(text: string)` — appends `text` to the exact expected `stderr`. When never called, `stderr` is unconstrained.
- `_expect_exit(code: u8)` — overrides the expected process exit code (`0..=255`) without changing the expected report outcome.
- `_expect_test_failure()` — marks the fixture as an expected failure (`XFAIL`). Passing unexpectedly is reported as `XPASS` and fails the run.
- `_expect_warning(code: string)` — records one expected warning with the given diagnostic `code` string.
- `_inject_stdin(text: string)` — appends `text` to the buffered standard input stream read by `std/io` (`read_line` / `read_stdin`).

## Path-Based Outcome Routing

The runner determines the expected `--run-report` (`chirp-run-report/v4`) outcome and default process exit code from the fixture path relative to the suite root before launching the binary:

| Fixture path | Expected outcome | Default exit code |
| --- | --- | --- |
| `syntax/` | `syntax_failure` | `1` |
| `error/` or `*_error.chirp` | `error` | `1` |
| `panic/` or `*_panic.chirp` | `panic` | `101` |
| `expectation_failure/` | `expectation_failure` | `1` |
| All other fixtures | `success` | `0` |

Reported outcomes and process exit codes are verified independently so a failing `_expect(false)` cannot mask a missing language **error**.

## Helper Modules & Dynamic-Only Fixtures

- **`fixtures/`**: Any directory named `fixtures` holds helper `.chirp` modules imported by tests and is skipped during standalone test discovery.
- **`dynamic_only/`**: Holds fixtures whose verdict relies specifically on Dynamic Chirp execution semantics (such as runtime trapping on observed **obligation** contradictions or `_promise(false)` panicking rather than failing static compilation). Pass `--exclude-dynamic-only` to `scripts/test_conformance.chirp` to skip these fixtures during discovery when validating a Static Chirp backend.

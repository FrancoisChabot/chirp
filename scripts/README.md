# Developer Scripts

## Conformance Test Runner (`test_conformance.chirp`)

`scripts/test_conformance.chirp` executes the `.chirp` conformance suite in [tests/conformance/](../tests/conformance/README.md) against a `chirp` executable using `--test --run-report <path>` (`chirp-run-report/v4`).

### Usage

From the repository root:

```bash
cargo build
target/debug/chirp scripts/test_conformance.chirp -- target/debug/chirp
```

`cargo test` also invokes this runner automatically via `tests/conformance.rs`.

### Options

- `-j`, `--jobs <N|auto>`: Accepted worker count option (`1` by default; currently executes sequentially until `std/work` lands).
- `--filter <substring>`: Run only fixtures whose relative path contains `<substring>`.
- `--suite <dir>`: Path to a custom conformance suite directory (defaults to `tests/conformance`).
- `--exclude-dynamic-only`: Skip `dynamic_only/` directories during fixture discovery.
- `--timeout <seconds>`: Per-test subprocess timeout (defaults to `5`s on POSIX, `15`s on Windows).

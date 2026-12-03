# Developer Scripts

## Conformance Test Runner (`test_conformance.py`)

`scripts/test_conformance.py` executes the `.chirp` conformance suite in [tests/conformance/](../tests/conformance/README.md) against a `chirp` executable using `--test --run-report <path>` (`chirp-run-report/v4`).

### Usage

From the repository root:

```bash
cargo build
python3 scripts/test_conformance.py -j auto target/debug/chirp
```

`cargo test` also invokes this runner automatically via `tests/conformance.rs`.

### Options

- `-j`, `--jobs <N|auto>`: Number of parallel worker threads (`1` by default; `auto` uses the system CPU count).
- `--filter <substring>`: Run only fixtures whose relative path contains `<substring>`.
- `--suite <dir>`: Path to a custom conformance suite directory (defaults to `tests/conformance`).
- `--exclude-dynamic-only`: Skip `dynamic_only/` directories during fixture discovery.
- `--timeout <seconds>`: Per-test subprocess timeout (defaults to `5`s on POSIX, `15`s on Windows).

### Chirp runner (`test_conformance.chirp`)

`scripts/test_conformance.chirp` is the standalone Chirp conformance runner backed by `std/cli`, `std/fs`, `std/io`, `std/json`, `std/optional`, `std/path`, `std/process`, `std/seq`, `std/string`, and `std/sys`:

```bash
cargo build
target/debug/chirp scripts/test_conformance.chirp -- target/debug/chirp
```

It supports the same CLI options as `scripts/test_conformance.py` (`--filter`, `--suite`, `--exclude-dynamic-only`, `--timeout`, and `-j`/`--jobs`). It currently executes sequentially until `std/work` (thread-isolated parallel execution) lands.

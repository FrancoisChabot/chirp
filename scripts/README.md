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

### Chirp runner design draft

The draft Chirp runner uses proposed standard-library APIs for CLI parsing, filesystem access, subprocess capture, JSON decoding, and bounded concurrency. It serves as a design reference for the eventual replacement of the Python runner. [Draft runner](../docs/design_targets/test_conformance.chirp)

Once the draft can run, pass `--suite tests/conformance` from the repository root. Its default suite path assumes the script lives in `scripts/`.

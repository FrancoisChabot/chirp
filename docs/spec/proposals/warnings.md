STATUS: Draft

# Proposal: Diagnostic Warnings

> [!Note]
> This proposal is informational as a standalone design document. Its sections are written for integration into the execution model, testing bootstrap, and CLI documentation. It supplies the shared warning rules for [Diagnostics for Disjoint Natures](disjoint_comparison_restrictions.md) and [Diagnostic for Mutable Bindings with Singleton Constraints](singleton_mut_constraint.md), and defines how project tests and conformance tests consume run reports.

## 1. Scope and conformance

- Dynamic and Static Chirp MAY emit non-fatal diagnostic warnings alongside ordinary execution or analysis.
- Emitting or omitting a warning MUST NOT alter program validity, evaluation, program I/O, results, reported run outcome, or the exit status of the Chirp invocation being reported. A test runner can fail a test whose diagnostic expectations are unmet.
- Language conformance permits implementations to omit any warning. Individual diagnostic proposals specify the conditions under which a warning MAY be emitted, its stable diagnostic code, and in-tree implementation test coverage.

## 2. Shared analysis and deduplication rules

- **Lexical-scope discipline:** Warnings grounded in static or flow analysis use facts available in the site's own lexical scope—such as parameter declarations, local *binding* *constraints*, lexical facts about outer *bindings*, and control-flow refinement. Call-site arguments, concrete captured *values* learned only from a particular *invocation*, and facts from inlining or specialized `result_space` analysis MUST NOT trigger these warnings.
- **Registry stability:** During staging, any proof supporting a warning MUST hold in every *permitted extension* of the *trait registry* from the state in which the facts are established, accounting for any registry mutations that evaluating preceding operands or subexpressions can perform. An open *trait*'s current lack of an *implementation* is insufficient on its own. After freezing, proofs use the frozen registry. See [registry stability](../02_exec_model.md#registry-stability-of-constraints).
- **Conservatism:** If a proof is inconclusive, omit the warning.
- **Deduplication:** Emit at most one warning with a given diagnostic code per source span per run.

## 3. Testing bootstrap (`_expect_warning`)

Add `_expect_warning(code: string)` as a `pub final` *binding* in the [testing bootstrap](../../../lib/chirp/boot/05_testing.chirp):

```chirp
let pub final _expect_warning = _import(key="testing.expect_warning", format="__chirp_boot");
```

- Under `--test`, each call records one expected warning with the given diagnostic `code` string.
- Outside `--test`, the directive validates its argument against its *parameter space* and completes normally without yielding a *value*, following the existing [harness directives](../../../tests/conformance/README.md#harness-directives-libchirpboot05_testingchirp).

## 4. Public run-report interface

`chirp --run-report <path>` writes a versioned UTF-8 JSON Lines report for a single invocation. Project test runners, CI integrations, editors, and the conformance runner can consume it. The option works with or without `--test`. The latter enables the [testing directives](../../../tests/conformance/README.md#harness-directives-libchirpboot05_testingchirp). Consumers capture stdout, stderr, and the process exit status separately.

- The first line contains `{"schema":"chirp-run-report/v4"}`. Each subsequent line is an event object identified by its `event` field. A completed report has zero or more `diagnostic` events, one `expectations` event, one `expectation_checks` event, and one final `outcome` event, in that order. A completed report covers normal completion as well as reported bootstrap, load, syntax, and evaluation failures. The CLI documentation publishes the schema. Incompatible changes require a new schema version.
- Each `diagnostic` event carries `phase`, `kind`, `message`, and `file`. A warning has `kind: "warning"` and a stable string `code`. Consumers compare warning codes independently of diagnostic wording. Include warnings collected during the invocation even when it ends in a failure. When a run report is requested, emit warnings through the report so their rendering does not affect stderr comparisons.
- Each `diagnostic` event also carries `span`, which is `null` when no source span is available. Otherwise it contains `start` and `end` positions in `file`, each with a one-based `line` and `column`. Columns count Unicode scalar values from the start of the line. The end position is exclusive.
- The `expectations` event retains `expected_stdout`, `expected_stderr`, `expected_exit`, and `expect_test_failure`. It adds `expected_warnings` as an array of strings, empty when no warning expectations were recorded. Repeated codes represent multiple expectations. The `expectation_checks` event retains the `count` of executed `_expect` checks, including a check that trapped.
- The final event's `outcome` field describes the invocation. Dynamic Chirp retains the v3 outcomes `success`, `boot_failure`, `load_failure`, `syntax_failure`, `error`, `panic`, and `expectation_failure`.

## 5. Project and conformance test runners

`chirp test` is the proposed command for running project tests locally and in CI. It runs each test file with test directives enabled, captures the process streams and exit status, and checks the completed run report. The conformance runner applies the same checks to its fixtures.

- Expect normal completion by default. Projects can declare a test file's expected outcome in runner metadata outside the Chirp source. The runner reads it before launching the test, so it can verify a syntax failure or a trap even when the source cannot record an expectation. The conformance runner can continue deriving expected outcomes from fixture paths.
- Compare the reported outcome, process exit status, and recorded output expectations independently. Use the CLI's default exit status for the expected outcome unless `_expect_exit` supplied an override. Compare each stream with its expected text when that expectation was recorded. An expected **panic** can pass a test. A run reporting `success` can fail its test if stdout differs from the expected text. `chirp test` reports test verdicts and returns a failing exit status when the suite fails.
- Match each recorded `_expect_warning` against a distinct warning with the same code in the completed report, regardless of diagnostic order or run outcome. This also matches warnings emitted before the directive ran. Missing expected warnings fail the test. Additional warnings are allowed.
- Use a fresh or cleared report destination for each invocation. Treat a missing, incomplete, malformed, or unsupported report as a runner failure. A timeout or an interrupted invocation can leave no complete report.

## 6. Implementation testing

In the in-tree implementation suite, cover the shared warning infrastructure itself:

- `_expect_warning` argument validation both outside `--test` (non-`string` arguments fail parameter admission as an **error**; valid `string` arguments complete normally without a *value*) and under `--test`.
- `chirp-run-report/v4` emission with and without `--test`, including warning codes, structured spans, and recorded expectations on both successful and failed runs.
- Runner failure on a missing or mismatched warning, and verification that repeated `_expect_warning` calls require distinct warning diagnostics. Verify that warnings leave stderr expectations unchanged when a report is requested.
- A project test expecting a syntax failure through external metadata and a test that fails its output expectation despite a `success` outcome. Verify that an incomplete report fails the run.
- Per-span deduplication confirming that repeated evaluation of a single warned source site emits at most one warning with that code per run.

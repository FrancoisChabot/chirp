mod common;

use std::cell::RefCell;
use std::fs;
use std::process::{Command, Stdio};
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, SourceMap, Span};
use common::{expect_error, run_ok};

#[test]
fn expect_warning_directive_outside_and_inside_test_mode() {
    // Outside `--test`: non-string argument fails parameter admission as an error.
    expect_error("_expect_warning(123);");
    // Outside `--test`: valid string argument completes normally without yielding a value.
    run_ok(r#"_expect_warning("disjoint-natures");"#);
    expect_error(r#"let v = _expect_warning("disjoint-natures");"#);

    // Under `--test`: records repeated expectations in order without altering evaluation.
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let cfg = EngineConfig {
        testing_enabled: true,
        ..Default::default()
    };
    let mut engine = Engine::new(cfg, io).unwrap();
    engine
        .eval_source(
            "<test>",
            r#"
            _expect_warning("disjoint-natures");
            _expect_warning("disjoint-natures");
            _expect_warning("singleton-mut-constraint");
            "#,
        )
        .unwrap();
    assert_eq!(
        engine.expectations().expected_warnings,
        vec![
            "disjoint-natures".to_string(),
            "disjoint-natures".to_string(),
            "singleton-mut-constraint".to_string(),
        ]
    );
}

#[test]
fn engine_warning_deduplication_and_unicode_scalar_spans() {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io).unwrap();
    let fid = engine
        .evaluator
        .sources
        .add_file("unicode.chirp", None, "// ∈\nlet x = 1 + 2;\n");
    // `"// ∈\n"` is 7 bytes; `"let x = "` is 8 bytes, so `1 + 2` is bytes 15..20 (line 2, col 9..14).
    let span_a = Some(Span::new(fid, 15, 20));
    let span_b = Some(Span::new(fid, 15, 16));

    // Repeated emission for the same (code, span) deduplicates to one warning.
    engine.emit_warning("eval", "demo-warn", "first", span_a);
    engine.emit_warning("eval", "demo-warn", "duplicate", span_a);
    // Different code on the same span is distinct.
    engine.emit_warning("eval", "other-warn", "other", span_a);
    // Same code on a different span is distinct.
    engine.emit_warning("eval", "demo-warn", "second site", span_b);

    assert_eq!(engine.warnings().len(), 3);
    assert_eq!(
        engine.warnings()[0].render(engine.sources()),
        "unicode.chirp:2:9: warning[demo-warn]: first"
    );

    // Verify SourceMap Unicode scalar column calculation on line 1 (`// ∈`, 1-based col 4..5).
    let mut sm = SourceMap::new();
    let ufid = sm.add_file("u.chirp", None, "// ∈\n");
    let file = sm.get(ufid).unwrap();
    assert_eq!(file.line_col(3), (1, 4));
    assert_eq!(file.line_col(3 + "∈".len()), (1, 5));
}

#[test]
fn run_report_v4_emission_with_and_without_test_flag() {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let tmp = std::env::temp_dir().join(format!("chirp_v4_report_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let ok_file = tmp.join("ok.chirp");
    fs::write(
        &ok_file,
        "_expect_warning(\"w1\");\n_expect_warning(\"w1\");\n_expect(true);\n",
    )
    .unwrap();
    let ok_report = tmp.join("ok.jsonl");

    // 1. Without `--test`: `_expect_warning` validates arg but records no expectations.
    let no_test_out = Command::new(bin)
        .arg("--run-report")
        .arg(&ok_report)
        .arg(&ok_file)
        .output()
        .unwrap();
    assert!(no_test_out.status.success());
    let no_test_jsonl = fs::read_to_string(&ok_report).unwrap();
    assert!(no_test_jsonl.starts_with("{\"schema\": \"chirp-run-report/v4\"}\n"));
    assert!(no_test_jsonl.contains("\"expected_warnings\": []"));
    assert!(no_test_jsonl.contains("\"outcome\": \"success\""));

    // 2. With `--test`: `expected_warnings` records both expectations.
    let test_out = Command::new(bin)
        .args(["--test", "--run-report"])
        .arg(&ok_report)
        .arg(&ok_file)
        .output()
        .unwrap();
    assert!(test_out.status.success());
    let test_jsonl = fs::read_to_string(&ok_report).unwrap();
    assert!(test_jsonl.contains("\"expected_warnings\": [\"w1\", \"w1\"]"));
    assert!(test_jsonl.contains("\"count\": 1"));

    // 3. Failed run with Unicode characters before error span preserves expectations & structured span.
    let err_file = tmp.join("err.chirp");
    fs::write(
        &err_file,
        "_expect_warning(\"w2\");\nlet x = \"∈\"; 1 / 0;\n",
    )
    .unwrap();
    let err_report = tmp.join("err.jsonl");
    let err_out = Command::new(bin)
        .args(["--test", "--run-report"])
        .arg(&err_report)
        .arg(&err_file)
        .output()
        .unwrap();
    assert_eq!(err_out.status.code(), Some(1));
    let err_jsonl = fs::read_to_string(&err_report).unwrap();
    assert!(err_jsonl.contains("\"kind\": \"error\", \"code\": null"));
    assert!(err_jsonl.contains("\"span\": {\"start\": {\"line\": 2, \"column\": 14}"));
    assert!(err_jsonl.contains("\"expected_warnings\": [\"w2\"]"));
    assert!(err_jsonl.contains("\"outcome\": \"error\""));

    let invalid_file = tmp.join("invalid_utf8.chirp");
    fs::write(&invalid_file, b"// \xff\n").unwrap();
    let invalid_report = tmp.join("invalid_utf8.jsonl");
    let invalid_out = Command::new(bin)
        .arg("--run-report")
        .arg(&invalid_report)
        .arg(&invalid_file)
        .output()
        .unwrap();
    assert_eq!(invalid_out.status.code(), Some(1));
    let invalid_jsonl = fs::read_to_string(&invalid_report).unwrap();
    assert!(invalid_jsonl.contains("\"phase\": \"syntax\", \"kind\": \"error\""));
    assert!(invalid_jsonl.contains("invalid UTF-8"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn cli_test_subcommand_checks_expectations_warnings_and_syntax_failures() {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let tmp = std::env::temp_dir().join(format!("chirp_cli_test_cmd_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // Passing self-contained test suite
    let pass_dir = tmp.join("pass");
    fs::create_dir_all(pass_dir.join("fixtures")).unwrap();
    fs::write(
        pass_dir.join("basic.chirp"),
        "let io = _import(\"std/io\");\n_expect_stdout(\"ok\\n\");\nio.print(\"ok\");\n_expect(1 + 1 == 2);\n",
    )
    .unwrap();
    fs::write(
        pass_dir.join("xfail.chirp"),
        "_expect_test_failure();\n_expect(false);\n",
    )
    .unwrap();
    // Ignored under `fixtures/`
    fs::write(pass_dir.join("fixtures").join("helper.chirp"), "1 / 0;\n").unwrap();

    let pass_out = Command::new(bin)
        .arg("test")
        .arg(&pass_dir)
        .output()
        .unwrap();
    let pass_stdout = String::from_utf8_lossy(&pass_out.stdout);
    assert!(pass_out.status.success(), "{pass_stdout}");
    assert!(pass_stdout.contains("1 passed, 1 expected failures (XFAIL)"));

    // Failing on stdout mismatch despite `success` outcome
    let stdout_fail = tmp.join("stdout_mismatch.chirp");
    fs::write(
        &stdout_fail,
        "let io = _import(\"std/io\");\n_expect_stdout(\"expected\\n\");\nio.print(\"actual\");\n",
    )
    .unwrap();
    let sf_out = Command::new(bin)
        .arg("test")
        .arg(&stdout_fail)
        .output()
        .unwrap();
    assert!(!sf_out.status.success());
    assert!(String::from_utf8_lossy(&sf_out.stdout).contains("Stdout mismatch"));

    // Failing on missing expected warning
    let warn_fail = tmp.join("missing_warn.chirp");
    fs::write(&warn_fail, "_expect_warning(\"disjoint-natures\");\n").unwrap();
    let wf_out = Command::new(bin)
        .arg("test")
        .arg(&warn_fail)
        .output()
        .unwrap();
    assert!(!wf_out.status.success());
    assert!(String::from_utf8_lossy(&wf_out.stdout).contains("Missing expected warning"));

    // Failing on syntax error
    let syn_fail = tmp.join("bad_syntax.chirp");
    fs::write(&syn_fail, "let x = ;\n").unwrap();
    let syn_out = Command::new(bin)
        .arg("test")
        .arg(&syn_fail)
        .output()
        .unwrap();
    assert!(!syn_out.status.success());
    assert!(String::from_utf8_lossy(&syn_out.stdout).contains("Run outcome mismatch"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn conformance_runner_rejects_missing_warning_and_incomplete_report() {
    let py = ["python3", "python"].into_iter().find(|cand| {
        Command::new(cand)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    });
    let Some(py) = py else {
        return;
    };

    let bin = env!("CARGO_BIN_EXE_chirp");
    let runner = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("scripts")
        .join("test_conformance.py");
    let tmp = std::env::temp_dir().join(format!("chirp_warn_runner_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // 1. Missing expected warning fails the conformance runner
    let warn_suite = tmp.join("warn_suite");
    fs::create_dir_all(&warn_suite).unwrap();
    fs::write(
        warn_suite.join("missing_warn.chirp"),
        "_expect_warning(\"disjoint-natures\");\n",
    )
    .unwrap();
    let warn_out = Command::new(py)
        .arg(&runner)
        .arg("--suite")
        .arg(&warn_suite)
        .arg(bin)
        .output()
        .unwrap();
    assert!(!warn_out.status.success());
    assert!(String::from_utf8_lossy(&warn_out.stdout).contains("Missing expected warning"));

    // 2. Incomplete report fails the conformance runner
    let fake_bin = tmp.join("fake_chirp.py");
    fs::write(
        &fake_bin,
        r#"#!/usr/bin/env python3
import sys
report_path = sys.argv[sys.argv.index("--run-report") + 1]
with open(report_path, "w", encoding="utf-8") as f:
    f.write('{"schema": "chirp-run-report/v4"}\n')
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&fake_bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_bin, perms).unwrap();
    }
    let inc_suite = tmp.join("inc_suite");
    fs::create_dir_all(&inc_suite).unwrap();
    fs::write(inc_suite.join("empty.chirp"), "").unwrap();

    let inc_out = Command::new(py)
        .arg(&runner)
        .arg("--suite")
        .arg(&inc_suite)
        .arg(&fake_bin)
        .output()
        .unwrap();
    assert!(!inc_out.status.success());
    assert!(String::from_utf8_lossy(&inc_out.stdout).contains("Incomplete run report"));

    let _ = fs::remove_dir_all(&tmp);
}

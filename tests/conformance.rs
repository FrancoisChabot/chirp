mod common;

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, TrapKind};
use common::run_with_config;

#[test]
fn russells_paradox_terminates_in_belongs_range_and_traps_safely_on_probe() {
    let cfg = EngineConfig {
        max_call_depth: 32,
        ..Default::default()
    };

    let (res, stdout) = run_with_config(
        r#"
        let io = _import("std/io");
        let r = { x: _Set | !(x ∈ x) };
        let probe() => r ∈ r;
        let ps_impl = _implementation(trait=_Set, on=_nature(of=r));
        io.print(ps_impl.belongs_range(self=r, candidates={r}));
        io.print(probe ∈ () -> bool);
        "#,
        cfg.clone(),
    );
    res.expect("defining r, probe, and querying belongs_range must succeed");
    assert_eq!(stdout, "{true, false}\ntrue\n");

    let (probe_res, _) = run_with_config(
        r#"
        let r = { x: _Set | !(x ∈ x) };
        let probe() => r ∈ r;
        probe();
        "#,
        cfg,
    );
    let trap = probe_res.expect_err("calling probe() must trap cleanly on recursion limit");
    assert_eq!(trap.kind, TrapKind::Error);
    assert!(trap.message.contains("depth"));
}

#[test]
fn freeze_seals_all_traits_and_exports_frozen_world() {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io.clone()).unwrap();

    engine
        .eval_source(
            "<stage>",
            r#"
            let io = _import("std/io");
            let T = _make_trait(fn(Self: _nature) => struct { tag: int });
            let t_int = _interface_of(T)(int);
            _implement(trait=T, on=int, impl=t_int(tag = 42));
            "#,
        )
        .unwrap();

    let world = engine.freeze();
    assert!(world.registry.is_frozen());
    assert!(world.globals.contains_key("_Set"));
    assert!(world.globals.contains_key("_Callable"));
    assert!(world.globals.contains_key("_Orderable"));
    assert!(world.globals.contains_key("_Add"));
    assert!(world.globals.contains_key("_Sub"));
    assert!(world.globals.contains_key("int"));

    // Idempotent re-registration succeeds after freeze
    engine
        .eval_source(
            "<post-freeze-same>",
            r#"
            _implement(trait=T, on=int, impl=t_int(tag = 42));
            io.print(_implementation(trait=T, on=int).tag);
            let x: ~T = "hello";
            io.print(x);
            "#,
        )
        .unwrap();
    assert_eq!(io.borrow().stdout, "42\nhello\n");

    // Adding a new nature to existing trait after freeze is an error
    let err1 = engine
        .eval_source(
            "<post-freeze-new-nature>",
            r#"
            _implement(trait=T, on=string, impl=_interface_of(T)(string)(tag = 1));
            "#,
        )
        .unwrap_err();
    assert_eq!(err1.kind, TrapKind::Error);

    // Even a trait newly created after freeze is sealed (`02_exec_model.md`)
    let err2 = engine
        .eval_source(
            "<post-freeze-new-trait>",
            r#"
            let U = _make_trait(fn(Self: _nature) => struct { id: int });
            _implement(trait=U, on=int, impl=_interface_of(U)(int)(id = 1));
            "#,
        )
        .unwrap_err();
    assert_eq!(err2.kind, TrapKind::Error);
}

#[test]
fn cli_end_to_end_exit_codes_and_io() {
    let bin = env!("CARGO_BIN_EXE_chirp");

    // -e success
    let ok = Command::new(bin)
        .args(["-e", r#"let io = _import("std/io"); io.print(21 + 21);"#])
        .output()
        .unwrap();
    assert!(ok.status.success());
    assert_eq!(String::from_utf8_lossy(&ok.stdout), "42\n");

    // -e error -> exit code 1
    let err = Command::new(bin).args(["-e", "1 / 0;"]).output().unwrap();
    assert_eq!(err.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&err.stderr).contains("error:"));

    // -e panic -> exit code 101
    let pan = Command::new(bin)
        .args(["-e", "_promise(false);"])
        .output()
        .unwrap();
    assert_eq!(pan.status.code(), Some(101));
    assert!(String::from_utf8_lossy(&pan.stderr).contains("panic:"));

    // stdin + std/io write + read_line
    let mut child = Command::new(bin)
        .args([
            "-e",
            r#"let io = _import("std/io"); io.write("hi "); io.print(io.read_line());"#,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"chirp\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "hi chirp\n");

    // File execution + --tokens + --ast-dump
    let tmp = std::env::temp_dir().join(format!("chirp_cli_test_{}.chirp", std::process::id()));
    fs::write(&tmp, "let io = _import(\"std/io\");\nio.print(10 ∈ u8);\n").unwrap();

    let f_out = Command::new(bin).arg(&tmp).output().unwrap();
    assert!(f_out.status.success());
    assert_eq!(String::from_utf8_lossy(&f_out.stdout), "true\n");

    let tok_out = Command::new(bin)
        .arg("--tokens")
        .arg(&tmp)
        .output()
        .unwrap();
    assert!(tok_out.status.success());

    let ast_out = Command::new(bin)
        .arg("--ast-dump")
        .arg(&tmp)
        .output()
        .unwrap();
    assert!(ast_out.status.success());

    let _ = fs::remove_file(&tmp);
}

#[test]
fn cli_fmt_subcommand() {
    let bin = env!("CARGO_BIN_EXE_chirp");

    // -e formatting
    let eval_fmt = Command::new(bin)
        .args(["fmt", "-e", "let x = a _union b _inter c;"])
        .output()
        .unwrap();
    assert!(eval_fmt.status.success());
    assert_eq!(
        String::from_utf8_lossy(&eval_fmt.stdout),
        "let x = a ∪ b ∩ c;"
    );

    // stdin (`-`) formatting
    let mut child = Command::new(bin)
        .args(["fmt", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"x _in s && y _notin t && (a _union b) == (a _inter b)\n")
        .unwrap();
    let stdin_fmt = child.wait_with_output().unwrap();
    assert!(stdin_fmt.status.success());
    assert_eq!(
        String::from_utf8_lossy(&stdin_fmt.stdout),
        "x ∈ s && y ∉ t && (a ∪ b) == (a ∩ b)\n"
    );

    // File --check, in-place format, and lexical error preservation
    let tmp = std::env::temp_dir().join(format!("chirp_fmt_test_{}.chirp", std::process::id()));
    let bad_tmp = std::env::temp_dir().join(format!("chirp_fmt_bad_{}.chirp", std::process::id()));
    fs::write(&tmp, "for (v _in 1..=3) do { _print(v); }\n").unwrap();
    fs::write(&bad_tmp, "let s = \"unterminated").unwrap();

    let check_dirty = Command::new(bin)
        .args(["fmt", "--check"])
        .arg(&tmp)
        .output()
        .unwrap();
    assert_eq!(check_dirty.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&check_dirty.stderr).contains(&tmp.display().to_string()));
    assert_eq!(
        fs::read_to_string(&tmp).unwrap(),
        "for (v _in 1..=3) do { _print(v); }\n"
    );

    let fmt_in_place = Command::new(bin).args(["fmt"]).arg(&tmp).output().unwrap();
    assert!(fmt_in_place.status.success());
    assert_eq!(
        fs::read_to_string(&tmp).unwrap(),
        "for (v ∈ 1..=3) do { _print(v); }\n"
    );

    let check_clean = Command::new(bin)
        .args(["fmt", "--check"])
        .arg(&tmp)
        .output()
        .unwrap();
    assert!(check_clean.status.success());

    let fmt_bad = Command::new(bin)
        .args(["fmt"])
        .arg(&bad_tmp)
        .output()
        .unwrap();
    assert_eq!(fmt_bad.status.code(), Some(1));
    assert_eq!(
        fs::read_to_string(&bad_tmp).unwrap(),
        "let s = \"unterminated"
    );

    let _ = fs::remove_file(&tmp);
    let _ = fs::remove_file(&bad_tmp);
}

/// Returns the first working Python 3 interpreter, or `None` to let callers skip.
/// If `CHIRP_REQUIRE_PYTHON` is set (CI does this), a missing interpreter panics instead,
/// so the conformance suite cannot pass by being skipped.
fn find_python3() -> Option<&'static str> {
    let found = ["python3", "python"].into_iter().find(|cand| {
        Command::new(cand)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    });
    if found.is_none() && std::env::var_os("CHIRP_REQUIRE_PYTHON").is_some() {
        panic!("CHIRP_REQUIRE_PYTHON is set but neither `python3` nor `python` is available");
    }
    found
}

#[test]
fn conformance_runner_self_tests_verdicts_and_xfail() {
    let Some(py) = find_python3() else {
        eprintln!("skipping conformance runner self-test: python3 not found");
        return;
    };
    let bin = env!("CARGO_BIN_EXE_chirp");
    let runner = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("scripts")
        .join("test_conformance.py");

    let tmp = std::env::temp_dir().join(format!("chirp_runner_selftest_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    // 1. Masked error self-test:
    // An `error/` fixture calling `_expect_exit(1); _expect(false);` exits with code 1,
    // matching `_expect_exit(1)`, MUST STILL FAIL because the reported outcome is
    // `expectation_failure` rather than `error`!
    let masked_suite = tmp.join("masked_suite");
    fs::create_dir_all(masked_suite.join("error")).unwrap();
    fs::write(
        masked_suite.join("error").join("masked.chirp"),
        "_expect_exit(1);\n_expect(false);\n",
    )
    .unwrap();

    let masked_out = Command::new(py)
        .arg(&runner)
        .arg("--suite")
        .arg(&masked_suite)
        .arg(bin)
        .output()
        .unwrap();
    assert!(
        !masked_out.status.success(),
        "runner must reject expectation_failure inside error/ even when exit code matches"
    );
    let masked_stdout = String::from_utf8_lossy(&masked_out.stdout);
    assert!(
        masked_stdout.contains("Run outcome mismatch: expected 'error', got 'expectation_failure'"),
        "unexpected runner output: {masked_stdout}"
    );

    // 2. Passing suite with `expectation_failure/`, `XFAIL`, and `fixtures/` skip:
    let ok_suite = tmp.join("ok_suite");
    fs::create_dir_all(ok_suite.join("expectation_failure")).unwrap();
    fs::create_dir_all(ok_suite.join("smoke").join("fixtures")).unwrap();
    fs::create_dir_all(ok_suite.join("dynamic_only")).unwrap();

    fs::write(
        ok_suite
            .join("expectation_failure")
            .join("expect_false.chirp"),
        "_expect(false);\n",
    )
    .unwrap();
    fs::write(
        ok_suite.join("smoke").join("xfail_demo.chirp"),
        "_expect_test_failure();\n_expect(1 == 2);\n",
    )
    .unwrap();
    // Helper under `fixtures/` would fail if executed as a standalone test, verifying skip!
    fs::write(
        ok_suite
            .join("smoke")
            .join("fixtures")
            .join("not_a_test.chirp"),
        "1 / 0;\n",
    )
    .unwrap();
    fs::write(
        ok_suite.join("dynamic_only").join("dyn_panic.chirp"),
        "_promise(false);\n",
    )
    .unwrap();

    let ok_out = Command::new(py)
        .arg(&runner)
        .arg("--suite")
        .arg(&ok_suite)
        .arg(bin)
        .output()
        .unwrap();
    let ok_stdout = String::from_utf8_lossy(&ok_out.stdout);
    assert!(
        ok_out.status.success(),
        "expected self-test suite to pass, got:\n{ok_stdout}"
    );
    assert!(ok_stdout.contains("2 passed, 1 expected failures (XFAIL)"));

    // 3. `--exclude-dynamic-only` skips `dynamic_only/` during discovery:
    let static_out = Command::new(py)
        .arg(&runner)
        .arg("--exclude-dynamic-only")
        .arg("--suite")
        .arg(&ok_suite)
        .arg(bin)
        .output()
        .unwrap();
    let static_stdout = String::from_utf8_lossy(&static_out.stdout);
    assert!(static_out.status.success(), "{static_stdout}");
    assert!(static_stdout.contains("1 passed, 1 expected failures (XFAIL)"));

    // 4. `XPASS` (`_expect_test_failure()` on a passing test) fails the runner:
    let xpass_suite = tmp.join("xpass_suite");
    fs::create_dir_all(&xpass_suite).unwrap();
    fs::write(
        xpass_suite.join("unexpected_pass.chirp"),
        "_expect_test_failure();\n_expect(true);\n",
    )
    .unwrap();
    let xpass_out = Command::new(py)
        .arg(&runner)
        .arg("--suite")
        .arg(&xpass_suite)
        .arg(bin)
        .output()
        .unwrap();
    assert!(!xpass_out.status.success());
    assert!(String::from_utf8_lossy(&xpass_out.stdout).contains("[XPASS]"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn chirp_conformance_runner_self_tests_verdicts_and_xfail() {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let runner = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("scripts")
        .join("test_conformance.chirp");

    let tmp = std::env::temp_dir().join(format!(
        "chirp_runner_chirp_selftest_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);

    // 1. Masked error self-test
    let masked_suite = tmp.join("masked_suite");
    fs::create_dir_all(masked_suite.join("error")).unwrap();
    fs::write(
        masked_suite.join("error").join("masked.chirp"),
        "_expect_exit(1);\n_expect(false);\n",
    )
    .unwrap();

    let masked_out = Command::new(bin)
        .arg(&runner)
        .arg("--")
        .arg("--suite")
        .arg(&masked_suite)
        .arg(bin)
        .output()
        .unwrap();
    assert!(
        !masked_out.status.success(),
        "chirp runner must reject expectation_failure inside error/ even when exit code matches"
    );
    let masked_stdout = String::from_utf8_lossy(&masked_out.stdout);
    assert!(
        masked_stdout.contains("Run outcome mismatch: expected 'error', got 'expectation_failure'"),
        "unexpected runner output:\nSTDOUT:\n{masked_stdout}\nSTDERR:\n{}",
        String::from_utf8_lossy(&masked_out.stderr)
    );

    // 2. Passing suite with `expectation_failure/`, `XFAIL`, and `fixtures/` skip
    let ok_suite = tmp.join("ok_suite");
    fs::create_dir_all(ok_suite.join("expectation_failure")).unwrap();
    fs::create_dir_all(ok_suite.join("smoke").join("fixtures")).unwrap();
    fs::create_dir_all(ok_suite.join("dynamic_only")).unwrap();

    fs::write(
        ok_suite
            .join("expectation_failure")
            .join("expect_false.chirp"),
        "_expect(false);\n",
    )
    .unwrap();
    fs::write(
        ok_suite.join("smoke").join("xfail_demo.chirp"),
        "_expect_test_failure();\n_expect(1 == 2);\n",
    )
    .unwrap();
    fs::write(
        ok_suite
            .join("smoke")
            .join("fixtures")
            .join("not_a_test.chirp"),
        "1 / 0;\n",
    )
    .unwrap();
    fs::write(
        ok_suite.join("dynamic_only").join("dyn_panic.chirp"),
        "_promise(false);\n",
    )
    .unwrap();

    let ok_out = Command::new(bin)
        .arg(&runner)
        .arg("--")
        .arg("--suite")
        .arg(&ok_suite)
        .arg(bin)
        .output()
        .unwrap();
    let ok_stdout = String::from_utf8_lossy(&ok_out.stdout);
    assert!(
        ok_out.status.success(),
        "expected self-test suite to pass, got:\nSTDOUT:\n{ok_stdout}\nSTDERR:\n{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert!(ok_stdout.contains("2 passed, 1 expected failures (XFAIL)"));

    // 3. `--exclude-dynamic-only` skips `dynamic_only/` during discovery
    let static_out = Command::new(bin)
        .arg(&runner)
        .arg("--")
        .arg("--exclude-dynamic-only")
        .arg("--suite")
        .arg(&ok_suite)
        .arg(bin)
        .output()
        .unwrap();
    let static_stdout = String::from_utf8_lossy(&static_out.stdout);
    assert!(static_out.status.success(), "{static_stdout}");
    assert!(static_stdout.contains("1 passed, 1 expected failures (XFAIL)"));

    // 4. `XPASS` (`_expect_test_failure()` on a passing test) fails the runner
    let xpass_suite = tmp.join("xpass_suite");
    fs::create_dir_all(&xpass_suite).unwrap();
    fs::write(
        xpass_suite.join("unexpected_pass.chirp"),
        "_expect_test_failure();\n_expect(true);\n",
    )
    .unwrap();
    let xpass_out = Command::new(bin)
        .arg(&runner)
        .arg("--")
        .arg("--suite")
        .arg(&xpass_suite)
        .arg(bin)
        .output()
        .unwrap();
    assert!(!xpass_out.status.success());
    assert!(String::from_utf8_lossy(&xpass_out.stdout).contains("[XPASS]"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn run_chirp_conformance_suite() {
    let Some(py) = find_python3() else {
        eprintln!("skipping .chirp conformance suite: python3 not found");
        return;
    };
    let bin = env!("CARGO_BIN_EXE_chirp");
    let runner = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("scripts")
        .join("test_conformance.py");

    let out = Command::new(py)
        .arg(&runner)
        .args(["-j", "auto"])
        .arg(bin)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "conformance suite failed:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"
    );
}

#[test]
fn checked_promise_reuses_evidence_only_for_scoped_validation() {
    use chirp::eval::sets::{belongs, validate_belonging};
    let mut engine = Engine::new(
        EngineConfig::default(),
        Rc::new(RefCell::new(CapturedIo::new())),
    )
    .unwrap();
    engine
        .eval_source("<test>", "let n = 3; let s = { x: int | x > 0 };")
        .unwrap();
    let eval = &mut engine.evaluator;
    let n = eval.env.get("n").unwrap().value.clone();
    let s = eval.env.get("s").unwrap().value.clone();
    eval.env.push_block();
    engine.eval_source("<test>", "_promise(n ∈ s);").unwrap();
    let eval = &mut engine.evaluator;
    // Exhaust the evaluator's nesting allowance to distinguish proof reuse from a fresh test.
    eval.belongs_depth = eval.config.max_call_depth + 1;
    eval.env.push_block();
    assert!(validate_belonging(eval, &n, &s, None).unwrap());
    assert!(belongs(eval, &n, &s, None).is_err());
    eval.env.pop_block();
    eval.env.push_frame();
    assert!(validate_belonging(eval, &n, &s, None).is_err());
    eval.env.pop_frame();
    eval.env.pop_block();
    assert!(validate_belonging(eval, &n, &s, None).is_err());
}

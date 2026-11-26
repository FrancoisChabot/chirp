mod common;

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, TrapKind};
use common::{expect_error, expect_panic, run_ok, run_stdout, run_with_config};

#[test]
fn russells_paradox_terminates_in_belongs_range_and_traps_safely_on_probe() {
    let cfg = EngineConfig {
        max_call_depth: 32,
        ..Default::default()
    };

    let (res, stdout) = run_with_config(
        r#"
        let r = { x: _Set | !(x ∈ x) };
        let probe = () => r ∈ r;
        let ps_impl = _implementation(trait=_Set, nature=_nature_of(r));
        _print(ps_impl.belongs_range(self=r, candidates={r}));
        _print(probe ∈ (() -> bool));
        "#,
        cfg.clone(),
    );
    res.expect("defining r, probe, and querying belongs_range must succeed");
    assert_eq!(stdout, "{true, false}\ntrue\n");

    let (probe_res, _) = run_with_config(
        r#"
        let r = { x: _Set | !(x ∈ x) };
        let probe = () => r ∈ r;
        probe();
        "#,
        cfg,
    );
    let trap = probe_res.expect_err("calling probe() must trap cleanly on recursion limit");
    assert_eq!(trap.kind, TrapKind::Error);
    assert!(trap.message.contains("depth"));
}

#[test]
fn error_vs_panic_matrix() {
    // Panics
    expect_panic("_promise(false);");
    expect_panic("_promise(1 == 2);");

    // Errors
    expect_error("1 / 0;");
    expect_error("1 % 0;");
    expect_error("if (1) 2 else 3;");
    expect_error("while (1) break;");
    expect_error("!1;");
    expect_error("1 && true;");
    expect_error("true && 1;");
    expect_error("false || 1;");
    expect_error("1 || false;");
    run_ok("let a: bool = true || 1; let b: bool = false && 1;");
    expect_error("1 ∈ 2;");
    expect_error("1 ⊆ int;");
    expect_error("int ⊂ 2;");
    expect_error("~1;");
    expect_error("int ∪ 1;");
    expect_error("int ∩ 1;");
    expect_error("int \\ 1;");
    expect_error("let x: 1 = 1;");
    expect_error("let x: u8 = 256;");
    expect_error("let mut x: u8 = 1; x = 300;");
    expect_error("let x = 1; x = 2;");
    expect_error("_promise(0);");
    expect_error("match (10) { 1 => 1, 2 => 2 };");
    expect_error("let f = () => do {}; let v = f();");
    expect_error("break;");
    expect_error("continue;");
}

#[test]
fn freeze_seals_all_traits_and_exports_frozen_world() {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io.clone()).unwrap();

    engine
        .eval_source(
            "<stage>",
            r#"
            let T = _make_trait((Self: _nature) => struct { tag: int });
            let t_int = _interface_of(T)(int);
            _implement(trait=T, on=int, impl=t_int({ tag = 42 }));
            "#,
        )
        .unwrap();

    let world = engine.freeze();
    assert!(world.registry.is_frozen());
    assert!(world.globals.contains_key("_Set"));
    assert!(world.globals.contains_key("_Callable"));
    assert!(world.globals.contains_key("int"));

    // Idempotent re-registration succeeds after freeze
    engine
        .eval_source(
            "<post-freeze-same>",
            r#"
            _implement(trait=T, on=int, impl=t_int({ tag = 42 }));
            _print(_implementation(trait=T, nature=int).tag);
            let x: ~T = "hello";
            _print(x);
            "#,
        )
        .unwrap();
    assert_eq!(io.borrow().stdout, "42\nhello\n");

    // Adding a new nature to existing trait after freeze is an error
    let err1 = engine
        .eval_source(
            "<post-freeze-new-nature>",
            r#"
            _implement(trait=T, on=string, impl=_interface_of(T)(string)({ tag = 1 }));
            "#,
        )
        .unwrap_err();
    assert_eq!(err1.kind, TrapKind::Error);

    // Even a trait newly created after freeze is sealed (`02_exec_model.md`)
    let err2 = engine
        .eval_source(
            "<post-freeze-new-trait>",
            r#"
            let U = _make_trait((Self: _nature) => struct { id: int });
            _implement(trait=U, on=int, impl=_interface_of(U)(int)({ id = 1 }));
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
        .args(["-e", "_print(21 + 21);"])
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

    // stdin + _write + _input
    let mut child = Command::new(bin)
        .args(["-e", r#"_write("hi "); _print(_input());"#])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"chirp\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "hi chirp\n");

    // File execution + --tokens + --ast-dump
    let tmp = std::env::temp_dir().join(format!("chirp_cli_test_{}.chirp", std::process::id()));
    fs::write(&tmp, "_print(10 ∈ u8);\n").unwrap();

    let f_out = Command::new(bin).arg(&tmp).output().unwrap();
    assert!(f_out.status.success());
    assert_eq!(String::from_utf8_lossy(&f_out.stdout), "true\n");

    let tok_out = Command::new(bin).arg("--tokens").arg(&tmp).output().unwrap();
    assert!(tok_out.status.success());

    let ast_out = Command::new(bin)
        .arg("--ast-dump")
        .arg(&tmp)
        .output()
        .unwrap();
    assert!(ast_out.status.success());

    let _ = fs::remove_file(&tmp);

    // Quick sanity check on run_ok / run_stdout in conformance
    run_ok("let a: u16 = 65535;");
    assert_eq!(run_stdout("_print('z' ∈ ('a'..='z'));"), "true\n");
}

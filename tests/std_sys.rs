mod common;

use std::fs;
use std::process::Command;

use chirp::{EngineConfig, TrapKind};
use common::run_with_config;

#[test]
fn engine_config_args_and_replace_args_outside_test_mode() {
    let cfg = EngineConfig {
        args: vec!["one".to_string(), "two".to_string()],
        testing_enabled: false,
        ..EngineConfig::default()
    };

    let (res, stdout) = run_with_config(
        r#"
        let io = _import("std/io");
        let sys = _import("std/sys");
        // Outside `--test`, `_replace_args` validates its argument and leaves args unchanged.
        _replace_args(["ignored"]);
        let argv = sys.args();
        io.print(_seq_len(argv));
        io.print(argv[0]);
        io.print(argv[1]);
        "#,
        cfg.clone(),
    );
    let outcome = res.expect("script should succeed");
    assert_eq!(outcome.exit_code, None);
    assert_eq!(stdout, "2\none\ntwo\n");

    // Argument validation still runs outside `--test`.
    let (err_res, _) = run_with_config("_replace_args([123]);", cfg);
    let trap = err_res.expect_err("non-string sequence must error outside --test");
    assert_eq!(trap.kind, TrapKind::Error);
}

#[test]
fn engine_exit_returns_exit_code_without_killing_host() {
    let (res, stdout) = run_with_config(
        r#"
        let io = _import("std/io");
        let sys = _import("std/sys");
        let helper() {
            io.print("entering");
            sys.exit(17);
            io.print("never");
        }
        helper();
        io.print("also never");
        "#,
        EngineConfig::default(),
    );
    let outcome = res.expect("sys.exit must unwind cleanly, not trap");
    assert_eq!(outcome.exit_code, Some(17));
    assert_eq!(outcome.last_value, None);
    assert_eq!(stdout, "entering\n");
}

#[test]
fn cli_forwards_args_after_double_dash_for_eval_and_file() {
    let bin = env!("CARGO_BIN_EXE_chirp");

    // `-e <code> -- <args...>` including flags like `--help` and `-v`
    let eval_out = Command::new(bin)
        .args([
            "-e",
            r#"let io = _import("std/io"); let sys = _import("std/sys"); let a = sys.args(); io.print(_seq_len(a)); for (s in a) { io.print(s); }"#,
            "--",
            "hello",
            "--help",
            "-v",
            "--",
        ])
        .output()
        .expect("run chirp -e");
    assert!(
        eval_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&eval_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&eval_out.stdout),
        "4\nhello\n--help\n-v\n--\n"
    );

    // `<file> -- <args...>`
    let tmp_dir = std::env::temp_dir().join(format!("chirp_std_sys_test_{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);
    let script_path = tmp_dir.join("echo_args.chirp");
    fs::write(
        &script_path,
        r#"let io = _import("std/io");
let sys = _import("std/sys");
let argv = sys.args();
io.print(_seq_len(argv));
for (s in argv) {
    io.print(s);
}
"#,
    )
    .expect("write temp script");

    let file_out = Command::new(bin)
        .arg(&script_path)
        .args(["--", "alpha", "beta"])
        .output()
        .expect("run chirp <file>");
    assert!(
        file_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&file_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&file_out.stdout),
        "2\nalpha\nbeta\n"
    );

    // Without `--`, extra positional arguments after `<file>` remain a CLI usage error.
    let bad_out = Command::new(bin)
        .arg(&script_path)
        .arg("unexpected")
        .output()
        .expect("run chirp with extra arg");
    assert_eq!(bad_out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&bad_out.stderr).contains("unexpected extra positional argument")
    );

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn cli_sys_exit_status_and_run_report() {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let tmp_dir =
        std::env::temp_dir().join(format!("chirp_std_sys_exit_test_{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);
    let report_path = tmp_dir.join("report.jsonl");

    let out = Command::new(bin)
        .args([
            "--run-report",
            report_path.to_str().unwrap(),
            "-e",
            r#"let io = _import("std/io"); let sys = _import("std/sys"); io.print("bye"); sys.exit(7); io.print("no");"#,
        ])
        .output()
        .expect("run chirp exit 7");

    assert_eq!(out.status.code(), Some(7));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "bye\n");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");

    let report = fs::read_to_string(&report_path).expect("read run report");
    assert!(
        report.contains(r#""outcome": "success""#),
        "expected clean success outcome in run report, got:\n{report}"
    );

    let zero_out = Command::new(bin)
        .args(["-e", r#"let sys = _import("std/sys"); sys.exit();"#])
        .output()
        .expect("run chirp exit 0");
    assert_eq!(zero_out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&zero_out.stdout), "");
    assert_eq!(String::from_utf8_lossy(&zero_out.stderr), "");

    let _ = fs::remove_dir_all(&tmp_dir);
}

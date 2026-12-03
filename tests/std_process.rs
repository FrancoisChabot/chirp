use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig};

#[test]
fn std_sys_platform_cpu_env_cwd_and_program_file() {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io).expect("init engine");
    engine
        .eval_source(
            "<std_sys_extra>",
            r#"
            let sys = _import("std/sys");
            let str = _import("std/string");
            let { nothing } = _import("std/optional");

            _promise(sys.program_file() == nothing);
            _promise(sys.platform ∈ string && str.len(sys.platform) > 0);
            _promise(sys.cpu_count() >= 1);
            _promise(sys.cwd() ∈ string);
            _promise(sys.env("CHIRP_DEFINITELY_UNSET_VAR_987654321") == nothing);
            "#,
        )
        .expect("std_sys extra queries should succeed");

    // Verify `sys.program_file()` returns the script path when invoked via CLI.
    let bin = env!("CARGO_BIN_EXE_chirp");
    let tmp = std::env::temp_dir().join(format!("chirp_progfile_{}.chirp", std::process::id()));
    std::fs::write(
        &tmp,
        r#"
        let io = _import("std/io");
        let sys = _import("std/sys");
        io.print(sys.program_file());
        "#,
    )
    .expect("write script");

    let out = Command::new(bin).arg(&tmp).output().expect("run chirp");
    let _ = std::fs::remove_file(&tmp);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        tmp.display().to_string()
    );
}

#[test]
fn std_process_capture_output_error_and_timeout() {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let src = format!(
        r#"
        let proc = _import("std/process");
        let str = _import("std/string");

        // 1. Capture stdout, stderr, and exit code from a child chirp process.
        let out = proc.capture([
            {bin:?},
            "-e",
            "let io = _import(\"std/io\"); let sys = _import(\"std/sys\"); io.print(\"hello\"); io.print(\"oops\", to=io.stderr); sys.exit(7);",
        ]);
        _promise(out ∈ proc.Output);
        _promise(out.code == 7);
        _promise(out.stdout == "hello\n");
        _promise(out.stderr == "oops\n");

        // 2. Missing executable returns `ProcessError`.
        let err = proc.capture(["/definitely/nonexistent/chirp_binary_xyz"]);
        _promise(err ∈ proc.ProcessError);
        _promise(str.len(err.error) > 0);

        // 3. Timeout kills a long-running child and returns `TimedOut`.
        let slow = proc.capture(
            [{bin:?}, "-e", "let mut i: int = 0; while (true) {{ i += 1; }}"],
            timeout=1,
        );
        _promise(slow ∈ proc.TimedOut);
        _promise(slow.timeout == 1);
        "#,
        bin = bin,
    );

    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io).expect("init engine");
    engine
        .eval_source("<std_process_test>", &src)
        .expect("std_process script should succeed");
}

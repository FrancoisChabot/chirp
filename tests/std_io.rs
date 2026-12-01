use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig};

#[test]
fn captured_io_routes_stdout_stderr_and_stdin() {
    let io = Rc::new(RefCell::new(CapturedIo::with_stdin(vec![
        "line1".to_string(),
        "line2".to_string(),
        "line3".to_string(),
    ])));
    let mut engine = Engine::new(EngineConfig::default(), io.clone()).expect("init engine");
    let res = engine.eval_source(
        "<std_io_test>",
        r#"
        let io = _import("std/io");
        let a = io.read_line();
        let rest = io.read_stdin();
        io.write("A=");
        io.print(a);
        io.write("REST=");
        io.write(rest);
        io.write("E1:", to=io.stderr);
        io.print("E2", to=io.stderr);
        "#,
    );
    res.expect("script should succeed");
    assert_eq!(io.borrow().stdout, "A=line1\nREST=line2\nline3\n");
    assert_eq!(io.borrow().stderr, "E1:E2\n");
}

#[test]
fn read_file_success_missing_invalid_utf8_and_line_iteration() {
    let tmp_dir = std::env::temp_dir().join(format!("chirp_std_io_test_{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);

    let ok_path = tmp_dir.join("sample.txt");
    fs::write(&ok_path, "alice,10\nbob,20\r\ncharlie,30\n").expect("write sample.txt");

    let bad_utf8_path = tmp_dir.join("bad.bin");
    fs::write(&bad_utf8_path, [0xffu8, 0xfe, 0xfd]).expect("write bad.bin");

    let missing_path = tmp_dir.join("does_not_exist.txt");
    let _ = fs::remove_file(&missing_path);

    let src = format!(
        r#"
        let io = _import("std/io");
        let str = _import("std/string");

        // 1. Reading a valid UTF-8 file yields a raw `string` and composes with `str.lines` / `str.split`.
        let ok = io.read_file({ok:?});
        _promise(ok ∈ io.ReadResult);
        _promise(ok ∈ string);
        _promise(!(ok ∈ io.IoError));

        for (line in str.lines(ok)) {{
            let mut col: int = 0;
            for (field in str.split(line, ",")) {{
                if (col == 0) {{
                    io.write(field);
                    io.write(":");
                }} else {{
                    io.print(field);
                }}
                col += 1;
            }}
        }}

        // 2. Missing file returns `io.IoError`, matching both nominal struct and structural `has` shape.
        let miss = io.read_file({miss:?});
        _promise(miss ∈ io.ReadResult);
        _promise(miss ∈ io.IoError);
        _promise(miss ∈ has {{ error: string }});
        _promise(!(miss ∈ string));
        _promise(str.len(miss.error) > 0);

        // 3. Invalid UTF-8 file returns `io.IoError`.
        let bad = io.read_file({bad:?});
        _promise(bad ∈ io.IoError);
        _promise(str.len(bad.error) > 0);
        "#,
        ok = ok_path.display().to_string(),
        miss = missing_path.display().to_string(),
        bad = bad_utf8_path.display().to_string(),
    );

    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io.clone()).expect("init engine");
    engine
        .eval_source("<read_file_test>", &src)
        .expect("read_file script should succeed");
    assert_eq!(io.borrow().stdout, "alice:10\nbob:20\ncharlie:30\n");

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn cli_std_io_pipes_stdin_stdout_and_stderr() {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let mut child = Command::new(bin)
        .args([
            "-e",
            r#"
            let io = _import("std/io");
            let head = io.read_line();
            let tail = io.read_stdin();
            io.print(head);
            io.write(tail);
            io.print("warn", to=io.stderr);
            "#,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn chirp");

    {
        let stdin = child.stdin.as_mut().expect("child stdin");
        stdin
            .write_all(b"hello\nworld\n!")
            .expect("write to child stdin");
    }
    let output = child.wait_with_output().expect("wait for chirp");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hello\nworld\n!");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "warn\n");
}

mod common;

use chirp::diag::{SourceMap, StackFrame, Trap, TrapKind};

#[test]
fn source_map_resolves_lines_and_columns() {
    let mut sm = SourceMap::new();
    let fid = sm.add_file("demo.chirp", None, "let x = 1;\nlet y = 22;");
    let file = sm.get(fid).unwrap();

    assert_eq!(file.line_col(0), (1, 1));
    assert_eq!(file.line_col(4), (1, 5));
    assert_eq!(file.line_col(11), (2, 1));
    assert_eq!(file.line_col(19), (2, 9));
    assert_eq!(file.line_text(1), "let x = 1;");
    assert_eq!(file.line_text(2), "let y = 22;");
}

#[test]
fn trap_renders_caret_and_backtrace() {
    let mut sm = SourceMap::new();
    let fid = sm.add_file("test.chirp", None, "let x : u8 = 300;\n");
    let span = chirp::diag::Span::new(fid, 13, 16);
    let trap = Trap::error("value 300 does not belong to constraint u8", Some(span))
        .with_backtrace(vec![StackFrame {
            name: "main".to_string(),
            span: Some(span),
        }]);

    let rendered = trap.render(&sm);
    assert!(rendered.contains("error: value 300 does not belong to constraint u8"));
    assert!(rendered.contains("test.chirp:1:14"));
    assert!(rendered.contains("^^^"));
    assert!(rendered.contains("stack backtrace:"));
}

#[test]
fn trap_kind_display() {
    assert_eq!(TrapKind::Error.to_string(), "error");
    assert_eq!(TrapKind::Panic.to_string(), "panic");
}

#[test]
fn harness_reports_error_on_undefined_binding() {
    let trap = common::expect_error("let x = undefined_name;");
    assert_eq!(trap.kind, TrapKind::Error);
}

#[test]
fn llm_guide_code_blocks_parse_cleanly() {
    let doc = include_str!("../docs/llm_guide.md");
    let mut blocks = 0usize;
    let mut rest = doc;
    while let Some(start) = rest.find("```chirp\n") {
        rest = &rest[start + "```chirp\n".len()..];
        let end = rest
            .find("```")
            .expect("unclosed ```chirp fence in llm_guide.md");
        let code = &rest[..end];
        rest = &rest[end + 3..];
        blocks += 1;

        let mut sm = SourceMap::new();
        let fid = sm.add_file(format!("llm_guide_block_{blocks}.chirp"), None, code);
        let tokens = chirp::syntax::lex(fid, code).unwrap_or_else(|t| {
            panic!(
                "lex error in llm_guide.md block #{blocks}:\n{}",
                t.render(&sm)
            )
        });
        chirp::syntax::parse(chirp::syntax::ModuleId(0), &tokens).unwrap_or_else(|t| {
            panic!(
                "parse error in llm_guide.md block #{blocks}:\n{}",
                t.render(&sm)
            )
        });
    }
    assert!(
        blocks > 0,
        "expected at least one ```chirp block in llm_guide.md"
    );
}

#[test]
fn cli_llm_man_prints_guide() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_chirp"))
        .arg("--llm-man")
        .output()
        .expect("failed to invoke chirp --llm-man");
    assert!(
        output.status.success(),
        "chirp --llm-man failed: {:?}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout must be UTF-8");
    assert_eq!(stdout, include_str!("../docs/llm_guide.md"));
}

#[test]
fn handbook_code_blocks_parse_cleanly() {
    let guide_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/guide");
    let mut entries: Vec<_> = std::fs::read_dir(&guide_dir)
        .expect("read docs/guide")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("md"))
        .collect();
    entries.sort();

    let mut total_blocks = 0usize;
    for path in entries {
        let doc = std::fs::read_to_string(&path).expect("read handbook file");
        let name = path.file_name().unwrap().to_string_lossy();
        let mut blocks = 0usize;
        let mut rest = doc.as_str();
        while let Some(start) = rest.find("```chirp\n") {
            rest = &rest[start + "```chirp\n".len()..];
            let end = rest
                .find("```")
                .unwrap_or_else(|| panic!("unclosed ```chirp fence in {name}"));
            let code = &rest[..end];
            rest = &rest[end + 3..];
            blocks += 1;
            total_blocks += 1;

            let mut sm = SourceMap::new();
            let fid = sm.add_file(format!("{name}#block{blocks}"), None, code);
            let tokens = chirp::syntax::lex(fid, code).unwrap_or_else(|t| {
                panic!("lex error in {name} block #{blocks}:\n{}", t.render(&sm))
            });
            chirp::syntax::parse(chirp::syntax::ModuleId(0), &tokens).unwrap_or_else(|t| {
                panic!("parse error in {name} block #{blocks}:\n{}", t.render(&sm))
            });
        }
    }
    assert!(total_blocks > 0, "expected ```chirp blocks in docs/guide/");
}

#[test]
fn cli_version_flags_print_package_version() {
    let expected = format!("chirp {}\n", env!("CARGO_PKG_VERSION"));
    for flag in ["--version", "-V"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_chirp"))
            .arg(flag)
            .output()
            .expect("failed to invoke chirp --version");
        assert!(
            output.status.success(),
            "{flag} failed: {:?}",
            output.status
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}

#[test]
fn cli_runs_standalone_outside_repo_and_respects_env_overrides() {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let tmp = std::env::temp_dir().join(format!("chirp_standalone_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("override_lib/std")).unwrap();
    std::fs::write(
        tmp.join("override_lib/std/custom.chirp"),
        "let pub answer = 42;\n",
    )
    .unwrap();

    // Runs from an arbitrary directory outside the repo using bundled boot + std.
    let standalone = std::process::Command::new(bin)
        .current_dir(&tmp)
        .args([
            "-e",
            r#"let io = _import("std/io"); let str = _import("std/string"); io.print(str.len("chirp"));"#,
        ])
        .output()
        .expect("run standalone chirp");
    assert!(
        standalone.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&standalone.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&standalone.stdout), "5\n");

    // `CHIRP_LIB_DIR` adds/overrides `std/` modules while still falling back to bundled `std/io`.
    let with_env = std::process::Command::new(bin)
        .current_dir(&tmp)
        .env("CHIRP_LIB_DIR", tmp.join("override_lib"))
        .args([
            "-e",
            r#"let io = _import("std/io"); let c = _import("std/custom"); io.print(c.answer);"#,
        ])
        .output()
        .expect("run chirp with CHIRP_LIB_DIR");
    assert!(
        with_env.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&with_env.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&with_env.stdout), "42\n");

    let _ = std::fs::remove_dir_all(&tmp);
}

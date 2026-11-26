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

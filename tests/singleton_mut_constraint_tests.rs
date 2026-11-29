mod common;

use std::cell::RefCell;
use std::fs;
use std::process::Command;
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, Warning};
use common::expect_error;

fn run_with_warnings(src: &str) -> Vec<Warning> {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io).unwrap();
    engine
        .eval_source("<test>", src)
        .expect("expected Chirp snippet to succeed");
    engine
        .warnings()
        .iter()
        .filter(|w| w.code == "singleton-mut-constraint")
        .cloned()
        .collect()
}

fn run_cli_test_and_report(name: &str, src: &str) -> (bool, String, String) {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let tmp =
        std::env::temp_dir().join(format!("chirp_singleton_mut_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let file = tmp.join(format!("{name}.chirp"));
    let report = tmp.join(format!("{name}.jsonl"));
    fs::write(&file, src).unwrap();

    let report_out = Command::new(bin)
        .args(["--test", "--run-report"])
        .arg(&report)
        .arg(&file)
        .output()
        .unwrap();
    let jsonl = fs::read_to_string(&report).unwrap();

    let test_out = Command::new(bin).arg("test").arg(&file).output().unwrap();
    let test_stdout = String::from_utf8_lossy(&test_out.stdout).into_owned();

    let _ = fs::remove_dir_all(&tmp);
    (
        report_out.status.success() && test_out.status.success(),
        jsonl,
        test_stdout,
    )
}

#[test]
fn positive_fixtures_literals_enum_and_flow_refinement() {
    // 1. Integer literal: warns, same-value reassignment succeeds, different value errors.
    let (ok, jsonl, out) = run_cli_test_and_report(
        "int_lit",
        r#"
        _expect_warning("singleton-mut-constraint");
        let mut count = 0;
        count = 0;
        _expect(count == 0);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"singleton-mut-constraint\""));
    expect_error("let mut count = 0; count = 1;");

    // 2. Boolean `false`
    let (ok, jsonl, out) = run_cli_test_and_report(
        "bool_false",
        r#"
        _expect_warning("singleton-mut-constraint");
        let mut closed = false;
        closed = false;
        _expect(closed == false);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"singleton-mut-constraint\""));
    expect_error("let mut closed = false; closed = true;");

    // 3. String and character literals
    let (ok, jsonl, out) = run_cli_test_and_report(
        "string_and_char",
        r#"
        _expect_warning("singleton-mut-constraint");
        _expect_warning("singleton-mut-constraint");
        let mut s = "";
        s = "";
        let mut c = 'a';
        c = 'a';
        _expect(s == "" && c == 'a');
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert_eq!(
        jsonl
            .matches("\"code\": \"singleton-mut-constraint\"")
            .count(),
        2,
        "{jsonl}"
    );
    expect_error("let mut s = \"\"; s = \"hi\";");
    expect_error("let mut c = 'a'; c = 'b';");

    // 4. Enum value
    let (ok, jsonl, out) = run_cli_test_and_report(
        "enum_val",
        r#"
        _expect_warning("singleton-mut-constraint");
        let TokenKind = enum { Let, Eof };
        let mut k = TokenKind.Eof;
        k = TokenKind.Eof;
        _expect(k == TokenKind.Eof);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"singleton-mut-constraint\""));
    expect_error(
        r#"
        let TokenKind = enum { Let, Eof };
        let mut k = TokenKind.Eof;
        k = TokenKind.Let;
        "#,
    );

    // 5. Flow-refined binding (`if (x == 0)` and `if (0 == x)`)
    let (ok, jsonl, out) = run_cli_test_and_report(
        "flow_refined",
        r#"
        _expect_warning("singleton-mut-constraint");
        let narrow_copy(x: int) {
            if (x == 0) {
                let mut y = x;
                y = 0;
                _expect(y == 0);
            }
        }
        narrow_copy(0);
        narrow_copy(5);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"singleton-mut-constraint\""));
    expect_error(
        r#"
        let narrow_copy(x: int) {
            if (x == 0) {
                let mut y = x;
                y = 1;
            }
        }
        narrow_copy(0);
        "#,
    );

    let w_sym = run_with_warnings(
        r#"
        let narrow_sym(x: int) {
            if (0 == x) {
                let mut y = x;
            }
        }
        "#,
    );
    assert_eq!(w_sym.len(), 1, "{w_sym:?}");

    // 6. Singleton range constraint (`0..=0`)
    let w_range = run_with_warnings(
        r#"
        let from_unit_range(x: 0..=0) {
            let mut y = x;
        }
        "#,
    );
    assert_eq!(w_range.len(), 1, "{w_range:?}");
}

#[test]
fn negative_cases_emit_no_singleton_mut_constraint_warnings_in_report() {
    let src = r#"
        // 1. Explicit constraint annotations (including explicit singletons)
        let mut i_u32: u32 = 0;
        let mut closed_b: bool = false;
        let mut pinned: {0} = 0;
        pinned = 0;

        // 2. Immutable declarations
        let immutable_zero = 0;
        let immutable_str = "";

        // 3. Explicit non-singleton constraint on an immutable binding
        let typed_zero: int = 0;
        let mut copy_typed = typed_zero;

        // 4. Non-singleton parameter constraint
        let copy_param(n: int) {
            let mut cur = n;
        }

        // 5. Lambda with explicit non-singleton result constraint
        let start(): int => 0;
        let mut n_from_start = start();

        // 6. Non-singleton branch constraint
        let branchy(ok: bool) {
            let mut x = if (ok) { 0 } else { 1 };
        }
        branchy(true);

        // 7. Call-site specialization does not trigger a warning
        let poly(x) {
            let mut m = x;
        }
        poly(0);

        // 8. Invocation-specific captures do not trigger a warning
        let make_mut(x) => fn() {
            let mut m = x;
        };
        let f = make_mut(0);
        f();

        // 9. Unreachable declarations
        if (false) {
            let mut dead_branch = 0;
        }
        if (true) {
            1;
        } else {
            let mut dead_else = 0;
        }

        // 10. Diverging (`{}`) initializer
        let unreachable_or_diverging(abort: fn(() -> {})) {
            let mut dead = abort();
            let mut after_dead = 0;
        }

        // 11. Open trait dependency (not provably singleton across all permitted extensions)
        let OpenT = _make_trait(fn(Self: _nature) => struct {});
        let open_mut(x: OpenT ∩ {0}) {
            let mut m = x;
        }
    "#;

    let (ok, jsonl, out) = run_cli_test_and_report("negative_cases", src);
    assert!(ok, "{out}\n{jsonl}");
    assert!(
        !jsonl.contains("\"code\": \"singleton-mut-constraint\""),
        "unexpected singleton-mut-constraint warning in report:\n{jsonl}"
    );
}

#[test]
fn repeated_evaluation_of_single_site_deduplicates_warning() {
    let (ok, jsonl, out) = run_cli_test_and_report(
        "dedup",
        r#"
        _expect_warning("singleton-mut-constraint");
        let step() {
            let mut k = 0;
            k = 0;
        }
        for (i ∈ 0..5) {
            step();
        }
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    let count = jsonl
        .matches("\"code\": \"singleton-mut-constraint\"")
        .count();
    assert_eq!(
        count, 1,
        "expected exactly 1 warning, got {count}:\n{jsonl}"
    );

    let (ok_loop, jsonl_loop, out_loop) = run_cli_test_and_report(
        "dedup_loop",
        r#"
        _expect_warning("singleton-mut-constraint");
        for (i ∈ 0..5) {
            let mut k = 0;
            k = 0;
        }
        "#,
    );
    assert!(ok_loop, "{out_loop}\n{jsonl_loop}");
    let count_loop = jsonl_loop
        .matches("\"code\": \"singleton-mut-constraint\"")
        .count();
    assert_eq!(
        count_loop, 1,
        "expected exactly 1 warning in loop, got {count_loop}:\n{jsonl_loop}"
    );
}

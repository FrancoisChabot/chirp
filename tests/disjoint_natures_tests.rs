mod common;

use std::cell::RefCell;
use std::fs;
use std::process::Command;
use std::rc::Rc;

use chirp::{CapturedIo, Engine, EngineConfig, Warning};

fn run_with_warnings(src: &str) -> Vec<Warning> {
    let io = Rc::new(RefCell::new(CapturedIo::new()));
    let mut engine = Engine::new(EngineConfig::default(), io).unwrap();
    engine
        .eval_source("<test>", src)
        .expect("expected Chirp snippet to succeed");
    engine
        .warnings()
        .iter()
        .filter(|w| w.code == "disjoint-natures")
        .cloned()
        .collect()
}

fn run_cli_test_and_report(name: &str, src: &str) -> (bool, String, String) {
    let bin = env!("CARGO_BIN_EXE_chirp");
    let tmp = std::env::temp_dir().join(format!("chirp_disjoint_{name}_{}", std::process::id()));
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
fn positive_fixtures_for_all_four_operators_and_empty_extension() {
    // 1. `==`
    let (ok, jsonl, out) = run_cli_test_and_report(
        "eq",
        r#"
        _expect_warning("disjoint-natures");
        _expect((1 == "hello") == false);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"disjoint-natures\""));

    // 2. `!=`
    let (ok, jsonl, out) = run_cli_test_and_report(
        "ne",
        r#"
        _expect_warning("disjoint-natures");
        _expect((1 != "hello") == true);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"disjoint-natures\""));

    // 3. `∈`
    let (ok, jsonl, out) = run_cli_test_and_report(
        "in",
        r#"
        _expect_warning("disjoint-natures");
        _expect((1 ∈ {"ready", "done"}) == false);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"disjoint-natures\""));
    assert!(jsonl.contains("can never yield `true`"));

    // 4. `∉`
    let (ok, jsonl, out) = run_cli_test_and_report(
        "notin",
        r#"
        _expect_warning("disjoint-natures");
        _expect((1 ∉ {"ready", "done"}) == true);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"disjoint-natures\""));
    assert!(jsonl.contains("can never yield `false`"));

    // 5. Empty-extension belonging (`x ∈ {}`) even when `x` is unconstrained
    let (ok, jsonl, out) = run_cli_test_and_report(
        "empty_in",
        r#"
        _expect_warning("disjoint-natures");
        let empty_check(pos x) => x ∈ {};
        _expect(empty_check(1) == false);
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    assert!(jsonl.contains("\"code\": \"disjoint-natures\""));
}

#[test]
fn positive_enum_struct_label_and_branch_refined_cases() {
    let w_enums = run_with_warnings(
        r#"
        let colors = enum { red, green };
        let signals = enum { red, green };
        _expect((colors.red == signals.red) == false);
        "#,
    );
    assert_eq!(w_enums.len(), 1, "{w_enums:?}");

    let w_branch = run_with_warnings(
        r#"
        let check(a, b) => if (a ∈ int && b ∈ string) {
            a == b
        } else {
            a == b
        };
        "#,
    );
    assert_eq!(w_branch.len(), 1, "{w_branch:?}");

    // `tok.kind == .Eof` warns; `tok.kind ∈ .Eof` does not warn.
    let w_label = run_with_warnings(
        r#"
        let TokenKind = enum { Ident, Eof };
        let Token = struct { kind: TokenKind };
        let is_eof_ok(tok: Token) => tok.kind ∈ .Eof;
        let is_eof_bug(tok: Token) => tok.kind == .Eof;
        "#,
    );
    assert_eq!(w_label.len(), 1, "{w_label:?}");
}

#[test]
fn negative_cases_emit_no_disjoint_natures_warnings_in_report() {
    let src = r#"
        // 1. Same nature
        let same_val = 1 == 2;

        // 2. Call-site specialization
        let equal(a, b) => a == b;
        let c1 = equal(a=1, b="hello");

        let accepts(v, S: _Set) => v ∈ S;
        let c2 = accepts(v=1, S={"ready", "done"});

        // 3. Invocation-specific captures
        let make_cmp(pos a) => fn(pos b) => a == b;
        let f = make_cmp(1);
        let c3 = f("hello");

        // 4. Open trait's current lack of an implementation
        let OpenT = _make_trait(fn(Self: _nature) => struct {});
        let open_eq(x: OpenT) => x == 1;
        let open_in(n: int) => n ∈ OpenT;

        // 5. Unreachable comparisons
        if (false) {
            let dead1 = 1 == "hello";
        }
        if (true) {
            1;
        } else {
            let dead2 = 1 == "hello";
        }
        let dead_abort(abort: fn(() -> {})) {
            let x = abort();
            x == "hello";
        }
        let dead_abort_expr(abort: fn(() -> {})) => abort() == "hello";
        let dead_empty_param(x: int ∩ string) => x == "hello";

        // 6. Right operand that may yield a non-set
        let non_set_rhs(x: int, s) => x ∈ s;
        let maybe_non_set(x: int, b: bool) => x ∈ (if (b) { {"a"} } else { 42 });

        // 7. Refinement invalidated by reassignment before comparison
        let mut x: int ∪ string = 1;
        if (x ∈ int) {
            x = "now";
            _expect((x == "now") == true);
        }

        // 8. Refinement invalidated within `lhs` before `rhs`
        let mut y: int ∪ string = 1;
        if (y ∈ int) {
            _expect(((do { y = "now"; "now" }) == y) == true);
        }
    "#;

    let (ok, jsonl, out) = run_cli_test_and_report("negative_cases", src);
    assert!(ok, "{out}\n{jsonl}");
    assert!(
        !jsonl.contains("\"code\": \"disjoint-natures\""),
        "unexpected disjoint-natures warning in report:\n{jsonl}"
    );
}

#[test]
fn repeated_evaluation_of_single_site_deduplicates_warning() {
    let (ok, jsonl, out) = run_cli_test_and_report(
        "dedup",
        r#"
        _expect_warning("disjoint-natures");
        let probe(pos n: int) => n ∈ {"ready", "done"};
        for (i ∈ 0..5) {
            _expect(probe(i) == false);
        }
        "#,
    );
    assert!(ok, "{out}\n{jsonl}");
    let count = jsonl.matches("\"code\": \"disjoint-natures\"").count();
    assert_eq!(
        count, 1,
        "expected exactly 1 warning, got {count}:\n{jsonl}"
    );
}

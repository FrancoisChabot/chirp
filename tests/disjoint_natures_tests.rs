use std::fs;
use std::process::Command;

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
    let count = jsonl.matches("\"code\":\"disjoint-natures\"").count();
    assert_eq!(
        count, 1,
        "expected exactly 1 warning, got {count}:\n{jsonl}"
    );
}

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

use clap::Args;

use crate::run_report::parse_run_report;

/// Run self-contained `.chirp` test files using `--test --run-report`.
///
/// Defaults to discovering `.chirp` files under the current directory.
#[derive(Debug, Args)]
pub struct TestArgs {
    /// Filter discovered tests by path substring
    #[arg(long, value_name = "SUBSTR")]
    pub filter: Option<String>,

    /// Override bootstrap directory (or CHIRP_BOOT_DIR)
    #[arg(long, value_name = "PATH")]
    pub boot_dir: Option<PathBuf>,

    /// Override stdlib/library root (or CHIRP_LIB_DIR)
    #[arg(long, value_name = "PATH")]
    pub lib_dir: Option<PathBuf>,

    /// Test files or directories to discover (defaults to `.`)
    #[arg(value_name = "PATH")]
    pub paths: Vec<PathBuf>,
}

fn collect_chirp_files(
    path: &Path,
    suite_root: Option<&Path>,
    out: &mut Vec<(PathBuf, Option<PathBuf>)>,
) -> Result<(), String> {
    if path.is_file() {
        out.push((path.to_path_buf(), suite_root.map(Path::to_path_buf)));
        return Ok(());
    }
    if !path.is_dir() {
        return Err(format!("test path does not exist: {}", path.display()));
    }
    let root = suite_root.unwrap_or(path);
    let mut entries = fs::read_dir(path)
        .map_err(|e| format!("could not read directory {}: {e}", path.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("could not read directory entry in {}: {e}", path.display()))?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let child = entry.path();
        let name = entry.file_name();
        if child.is_dir() {
            if name == "fixtures" {
                continue;
            }
            collect_chirp_files(&child, Some(root), out)?;
        } else if child.extension().and_then(|s| s.to_str()) == Some("chirp") {
            out.push((child, Some(root.to_path_buf())));
        }
    }
    Ok(())
}

fn expected_verdict(file_path: &Path, suite_root: Option<&Path>) -> (&'static str, i32) {
    let rel = match suite_root {
        Some(root) => file_path.strip_prefix(root).unwrap_or(file_path),
        None => file_path,
    };
    let mut dir_parts: Vec<&str> = Vec::new();
    if let Some(root) = suite_root {
        if let Some(root_name) = root.file_name().and_then(|s| s.to_str()) {
            if matches!(
                root_name,
                "syntax" | "expectation_failure" | "panic" | "error"
            ) {
                dir_parts.push(root_name);
            }
        }
    }
    if let Some(parent) = rel.parent() {
        for comp in parent.components() {
            if let std::path::Component::Normal(os) = comp {
                if let Some(s) = os.to_str() {
                    dir_parts.push(s);
                }
            }
        }
    }
    let filename = rel.file_name().and_then(|s| s.to_str()).unwrap_or("");

    if dir_parts.contains(&"syntax") {
        return ("syntax_failure", 1);
    }
    if dir_parts.contains(&"expectation_failure") {
        return ("expectation_failure", 1);
    }
    if dir_parts.contains(&"panic") || filename.ends_with("_panic.chirp") {
        return ("panic", 101);
    }
    if dir_parts.contains(&"error") || filename.ends_with("_error.chirp") {
        return ("error", 1);
    }
    ("success", 0)
}

fn run_single_test(
    chirp_bin: &Path,
    file_path: &Path,
    suite_root: Option<&Path>,
    boot_dir: Option<&Path>,
    lib_dir: Option<&Path>,
    report_path: &Path,
) -> (bool, String, bool) {
    if let Err(e) = fs::write(report_path, b"") {
        return (
            false,
            format!(
                "Could not prepare report file {}: {e}",
                report_path.display()
            ),
            false,
        );
    }

    let mut cmd = Command::new(chirp_bin);
    cmd.arg("--test").arg("--run-report").arg(report_path);
    if let Some(dir) = boot_dir {
        cmd.arg("--boot-dir").arg(dir);
    }
    if let Some(dir) = lib_dir {
        cmd.arg("--lib-dir").arg(dir);
    }
    cmd.arg(file_path);

    let output = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            return (false, format!("Failed to launch test process: {e}"), false);
        }
    };

    let report = match parse_run_report(report_path) {
        Ok(r) => r,
        Err(e) => return (false, e, false),
    };

    let (expected_outcome, default_exit) = expected_verdict(file_path, suite_root);
    let expected_exit = report.expected_exit.map(i32::from).unwrap_or(default_exit);
    let actual_exit = output.status.code().unwrap_or(-1);
    let actual_stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let actual_stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let actual_outcome = report.outcome.as_deref().unwrap_or("");

    let mut failures = Vec::new();
    let mut stderr_attached = false;

    if actual_exit != expected_exit {
        failures.push(format!(
            "Interpreter exit code mismatch: expected {expected_exit}, got {actual_exit}"
        ));
        if !actual_stderr.is_empty() {
            failures.push(format!("Stderr output:\n{}", actual_stderr.trim_end()));
            stderr_attached = true;
        }
    }

    if actual_outcome != expected_outcome {
        failures.push(format!(
            "Run outcome mismatch: expected '{expected_outcome}', got '{actual_outcome}'"
        ));
        if !actual_stderr.is_empty() && !stderr_attached {
            failures.push(format!("Stderr output:\n{}", actual_stderr.trim_end()));
        }
    }

    if let Some(exp_out) = &report.expected_stdout {
        if &actual_stdout != exp_out {
            failures.push(format!(
                "Stdout mismatch:\n  Expected: {exp_out:?}\n  Actual:   {actual_stdout:?}"
            ));
        }
    }

    if let Some(exp_err) = &report.expected_stderr {
        if &actual_stderr != exp_err {
            failures.push(format!(
                "Stderr mismatch:\n  Expected: {exp_err:?}\n  Actual:   {actual_stderr:?}"
            ));
        }
    }

    let mut available_warnings = report.warning_codes;
    for expected_code in &report.expected_warnings {
        if let Some(idx) = available_warnings.iter().position(|c| c == expected_code) {
            available_warnings.remove(idx);
        } else {
            failures.push(format!("Missing expected warning: {expected_code:?}"));
        }
    }

    if failures.is_empty() {
        (true, String::new(), report.expect_test_failure)
    } else {
        (false, failures.join("\n"), report.expect_test_failure)
    }
}

pub fn run_test_cmd(cli: TestArgs) {
    let paths = if cli.paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        cli.paths
    };

    let mut test_files = Vec::new();
    for path in &paths {
        if let Err(msg) = collect_chirp_files(path, None, &mut test_files) {
            eprintln!("error: {msg}");
            process::exit(1);
        }
    }
    test_files.sort_by(|a, b| a.0.cmp(&b.0));
    test_files.dedup_by(|a, b| a.0 == b.0);

    if let Some(filter) = &cli.filter {
        test_files.retain(|(p, _)| p.to_string_lossy().contains(filter.as_str()));
    }

    if test_files.is_empty() {
        eprintln!("No .chirp tests found.");
        process::exit(1);
    }

    let chirp_bin = match env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: could not locate chirp executable: {e}");
            process::exit(1);
        }
    };

    let report_path = env::temp_dir().join(format!("chirp_test_report_{}.jsonl", process::id()));

    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut xfail = 0usize;
    let mut xpass = 0usize;

    for (file, suite_root) in &test_files {
        let name = file.display().to_string();
        let (ok, detail, expect_failure) = run_single_test(
            &chirp_bin,
            file,
            suite_root.as_deref(),
            cli.boot_dir.as_deref(),
            cli.lib_dir.as_deref(),
            &report_path,
        );
        match (ok, expect_failure) {
            (true, true) => {
                println!("[XPASS] {name} (Unexpectedly passed; remove _expect_test_failure();)");
                xpass += 1;
            }
            (true, false) => {
                println!("[PASS]  {name}");
                passed += 1;
            }
            (false, true) => {
                println!("[XFAIL] {name}");
                xfail += 1;
            }
            (false, false) => {
                println!("[FAIL]  {name}");
                println!("----------------------------------------");
                println!("{detail}");
                println!("----------------------------------------");
                failed += 1;
            }
        }
    }

    let _ = fs::remove_file(&report_path);

    println!("Summary: {passed} passed, {xfail} expected failures (XFAIL)");
    if failed > 0 || xpass > 0 {
        println!("Errors: {failed} unexpected failures, {xpass} unexpected passes (XPASS)");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::expected_verdict;
    use std::path::Path;

    #[test]
    fn expected_verdict_matches_conformance_rules() {
        let root = Path::new("tests/conformance");
        assert_eq!(
            expected_verdict(Path::new("tests/conformance/smoke/hello.chirp"), Some(root)),
            ("success", 0)
        );
        assert_eq!(
            expected_verdict(
                Path::new("tests/conformance/trait/invalid_factory_error.chirp"),
                Some(root),
            ),
            ("error", 1)
        );
        assert_eq!(
            expected_verdict(
                Path::new("tests/conformance/error/some_case.chirp"),
                Some(root),
            ),
            ("error", 1)
        );
        assert_eq!(
            expected_verdict(Path::new("tests/conformance/panic/boom.chirp"), Some(root),),
            ("panic", 101)
        );
        assert_eq!(
            expected_verdict(
                Path::new("tests/conformance/boot/promise_panic.chirp"),
                Some(root),
            ),
            ("panic", 101)
        );
        assert_eq!(
            expected_verdict(Path::new("tests/conformance/syntax/bad.chirp"), Some(root),),
            ("syntax_failure", 1)
        );
        assert_eq!(
            expected_verdict(
                Path::new("tests/conformance/expectation_failure/fail.chirp"),
                Some(root),
            ),
            ("expectation_failure", 1)
        );
    }
}

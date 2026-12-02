use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

const EXPECTED_REPORT_SCHEMA: &str = "chirp-run-report/v4";

struct TestArgs {
    filter: Option<String>,
    boot_dir: Option<PathBuf>,
    lib_dir: Option<PathBuf>,
    paths: Vec<PathBuf>,
}

fn print_test_usage() {
    eprintln!(
        "Usage: chirp test [OPTIONS] [<path>...]\n\
         \n\
         Run self-contained `.chirp` test files using `--test --run-report`.\n\
         Defaults to discovering `.chirp` files under the current directory.\n\
         \n\
         Options:\n\
         \x20 --filter <substr>      Filter discovered tests by path substring\n\
         \x20 --boot-dir <path>      Override bootstrap directory (or CHIRP_BOOT_DIR)\n\
         \x20 --lib-dir <path>       Override stdlib/library root (or CHIRP_LIB_DIR)\n\
         \x20 -h, --help             Show this help message"
    );
}

fn parse_test_args(args: impl Iterator<Item = String>) -> Result<TestArgs, String> {
    let mut args = args.peekable();
    let mut out = TestArgs {
        filter: None,
        boot_dir: None,
        lib_dir: None,
        paths: Vec::new(),
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_test_usage();
                process::exit(0);
            }
            "--filter" => {
                let val = args
                    .next()
                    .ok_or_else(|| "missing argument for --filter".to_string())?;
                out.filter = Some(val);
            }

            "--boot-dir" => {
                let val = args
                    .next()
                    .ok_or_else(|| "missing argument for --boot-dir".to_string())?;
                out.boot_dir = Some(PathBuf::from(val));
            }

            "--lib-dir" => {
                let val = args
                    .next()
                    .ok_or_else(|| "missing argument for --lib-dir".to_string())?;
                out.lib_dir = Some(PathBuf::from(val));
            }

            _ if arg.starts_with('-') => {
                return Err(format!("unknown option for test: {arg}"));
            }
            _ => out.paths.push(PathBuf::from(arg)),
        }
    }

    if out.paths.is_empty() {
        out.paths.push(PathBuf::from("."));
    }
    Ok(out)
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

// --- Minimal RFC 8259 JSON parser for run-report validation ---

#[derive(Debug, Clone, PartialEq)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(i64),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            JsonValue::Object(m) => Some(m),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            JsonValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(a) => Some(a),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        let b = self
            .peek()
            .ok_or_else(|| "unexpected end of JSON".to_string())?;
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => Ok(JsonValue::String(self.parse_string()?)),
            b't' => {
                if self.bytes[self.pos..].starts_with(b"true") {
                    self.pos += 4;
                    Ok(JsonValue::Bool(true))
                } else {
                    Err("invalid literal in JSON".to_string())
                }
            }

            b'f' => {
                if self.bytes[self.pos..].starts_with(b"false") {
                    self.pos += 5;
                    Ok(JsonValue::Bool(false))
                } else {
                    Err("invalid literal in JSON".to_string())
                }
            }

            b'n' => {
                if self.bytes[self.pos..].starts_with(b"null") {
                    self.pos += 4;
                    Ok(JsonValue::Null)
                } else {
                    Err("invalid literal in JSON".to_string())
                }
            }

            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(format!("unexpected byte in JSON: {}", b as char)),
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err("expected ':' in JSON object".to_string());
            }
            self.pos += 1;
            let val = self.parse_value()?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err("expected ',' or '}' in JSON object".to_string()),
            }
        }
        Ok(JsonValue::Object(map))
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            let val = self.parse_value()?;
            items.push(val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err("expected ',' or ']' in JSON array".to_string()),
            }
        }
        Ok(JsonValue::Array(items))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err("expected JSON string".to_string());
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| "unterminated JSON escape".to_string())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        if self.pos + 4 > self.bytes.len() {
                            return Err("incomplete \\u escape".to_string());
                        }
                        let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
                            .map_err(|_| "invalid UTF-8 in \\u escape".to_string())?;
                        let cp = u32::from_str_radix(hex, 16)
                            .map_err(|_| "invalid hex in \\u escape".to_string())?;
                        self.pos += 4;
                        let ch = char::from_u32(cp)
                            .ok_or_else(|| "invalid Unicode scalar in \\u escape".to_string())?;
                        out.push(ch);
                    }

                    _ => return Err("invalid JSON escape sequence".to_string()),
                }
            } else {
                let s = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                let ch = s.chars().next().unwrap();
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid number".to_string())?;
        let n = s
            .parse::<i64>()
            .map_err(|_| format!("invalid integer in JSON: {s}"))?;
        Ok(JsonValue::Number(n))
    }
}

fn parse_json_line(line: &str) -> Result<JsonValue, String> {
    let mut parser = JsonParser::new(line);
    let val = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err("trailing characters after JSON object".to_string());
    }
    Ok(val)
}

#[derive(Default)]
struct ParsedReport {
    schema: Option<String>,
    warning_codes: Vec<String>,
    expected_stdout: Option<String>,
    expected_stderr: Option<String>,
    expected_exit: Option<u8>,
    expect_test_failure: bool,
    expected_warnings: Vec<String>,
    outcome: Option<String>,
}

fn parse_run_report(report_path: &Path) -> Result<ParsedReport, String> {
    let content = fs::read_to_string(report_path)
        .map_err(|e| format!("Could not read run report {}: {e}", report_path.display()))?;
    let mut parsed = ParsedReport::default();
    let mut stage = 0u8; // 0: expect schema, 1: diagnostics, 2: after expectations, 3: after expectation_checks, 4: after outcome

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val = parse_json_line(trimmed)?;
        let obj = val
            .as_object()
            .ok_or_else(|| "run report line is not a JSON object".to_string())?;

        if stage == 0 {
            let schema = obj
                .get("schema")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "first run report line missing schema".to_string())?;
            if schema != EXPECTED_REPORT_SCHEMA {
                return Err(format!(
                    "Report schema mismatch: expected '{EXPECTED_REPORT_SCHEMA}', got '{schema}'"
                ));
            }
            parsed.schema = Some(schema.to_string());
            stage = 1;
            continue;
        }

        let event = obj
            .get("event")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "run report line missing event field".to_string())?;
        match (stage, event) {
            (1, "diagnostic") => {
                if obj.get("kind").and_then(|v| v.as_str()) == Some("warning") {
                    let code = obj
                        .get("code")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| "warning diagnostic missing string code".to_string())?;
                    parsed.warning_codes.push(code.to_string());
                }
            }

            (1, "expectations") => {
                if let Some(v) = obj.get("expected_stdout") {
                    parsed.expected_stdout = match v {
                        JsonValue::Null => None,
                        JsonValue::String(s) => Some(s.clone()),
                        _ => return Err("invalid expected_stdout in report".to_string()),
                    };
                }
                if let Some(v) = obj.get("expected_stderr") {
                    parsed.expected_stderr = match v {
                        JsonValue::Null => None,
                        JsonValue::String(s) => Some(s.clone()),
                        _ => return Err("invalid expected_stderr in report".to_string()),
                    };
                }
                if let Some(v) = obj.get("expected_exit") {
                    parsed.expected_exit = match v {
                        JsonValue::Null => None,
                        JsonValue::Number(n) => Some(
                            u8::try_from(*n)
                                .map_err(|_| "invalid expected_exit in report".to_string())?,
                        ),
                        _ => return Err("invalid expected_exit in report".to_string()),
                    };
                }
                parsed.expect_test_failure = obj
                    .get("expect_test_failure")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let warnings_arr = obj
                    .get("expected_warnings")
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| {
                        "expectations event missing expected_warnings array".to_string()
                    })?;
                for item in warnings_arr {
                    let code = item
                        .as_str()
                        .ok_or_else(|| "expected_warnings entry must be a string".to_string())?;
                    parsed.expected_warnings.push(code.to_string());
                }
                stage = 2;
            }

            (2, "expectation_checks") => {
                let _count = obj
                    .get("count")
                    .and_then(|v| v.as_i64())
                    .ok_or_else(|| "expectation_checks missing count".to_string())?;
                stage = 3;
            }

            (3, "outcome") => {
                let outcome = obj
                    .get("outcome")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "outcome event missing outcome".to_string())?;
                parsed.outcome = Some(outcome.to_string());
                stage = 4;
            }

            _ => {
                return Err(format!(
                    "unexpected or out-of-order run report event '{event}' at stage {stage}"
                ));
            }
        }
    }

    if stage != 4 || parsed.schema.is_none() || parsed.outcome.is_none() {
        return Err("incomplete run report".to_string());
    }
    Ok(parsed)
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

pub fn run_test_cmd(args: impl Iterator<Item = String>) {
    let cli = match parse_test_args(args) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("error: {msg}");
            print_test_usage();
            process::exit(2);
        }
    };

    let mut test_files = Vec::new();
    for path in &cli.paths {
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

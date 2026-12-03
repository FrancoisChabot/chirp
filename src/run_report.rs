use std::fs;
use std::io::Write;
use std::path::Path;

use chirp::{Expectations, SourceMap, Span};
use serde::{Deserialize, Serialize};

pub const REPORT_SCHEMA: &str = "chirp-run-report/v4";

#[derive(Debug, Serialize, Deserialize)]
pub struct SchemaHeader {
    pub schema: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReportPos {
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReportSpan {
    pub start: ReportPos,
    pub end: ReportPos,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ReportEvent {
    Diagnostic {
        phase: String,
        kind: String,
        code: Option<String>,
        message: String,
        file: String,
        span: Option<ReportSpan>,
    },
    Expectations {
        #[serde(default)]
        expected_stdout: Option<String>,
        #[serde(default)]
        expected_stderr: Option<String>,
        #[serde(default)]
        expected_exit: Option<u8>,
        #[serde(default)]
        expect_test_failure: bool,
        expected_warnings: Vec<String>,
    },
    ExpectationChecks {
        count: usize,
    },
    Outcome {
        outcome: String,
    },
}

pub struct ReportDiagnostic {
    pub phase: &'static str,
    pub kind: String,
    pub code: Option<String>,
    pub message: String,
    pub file: String,
    pub span: Option<Span>,
}

fn resolve_report_span(span: Option<Span>, sources: Option<&SourceMap>) -> Option<ReportSpan> {
    let file = sources?.get(span?.file)?;
    let sp = span?;
    let (start_line, start_col) = file.line_col(sp.start);
    let (end_line, end_col) = file.line_col(sp.end);
    Some(ReportSpan {
        start: ReportPos {
            line: start_line,
            column: start_col,
        },
        end: ReportPos {
            line: end_line,
            column: end_col,
        },
    })
}

fn push_json_line<T: Serialize>(buf: &mut String, value: &T) -> Result<(), String> {
    let line =
        serde_json::to_string(value).map_err(|e| format!("failed to serialize run report: {e}"))?;
    buf.push_str(&line);
    buf.push('\n');
    Ok(())
}

pub fn write_run_report(
    report_path: &Path,
    diagnostics: &[ReportDiagnostic],
    sources: Option<&SourceMap>,
    expectations: &Expectations,
    outcome: &str,
) -> Result<(), String> {
    let mut f = fs::File::create(report_path)
        .map_err(|e| format!("could not write run report {}: {e}", report_path.display()))?;

    let mut buf = String::new();
    push_json_line(
        &mut buf,
        &SchemaHeader {
            schema: REPORT_SCHEMA.to_string(),
        },
    )?;

    for d in diagnostics {
        push_json_line(
            &mut buf,
            &ReportEvent::Diagnostic {
                phase: d.phase.to_string(),
                kind: d.kind.clone(),
                code: d.code.clone(),
                message: d.message.clone(),
                file: d.file.clone(),
                span: resolve_report_span(d.span, sources),
            },
        )?;
    }

    push_json_line(
        &mut buf,
        &ReportEvent::Expectations {
            expected_stdout: expectations.expected_stdout.clone(),
            expected_stderr: expectations.expected_stderr.clone(),
            expected_exit: expectations.expected_exit,
            expect_test_failure: expectations.expect_test_failure,
            expected_warnings: expectations.expected_warnings.clone(),
        },
    )?;

    push_json_line(
        &mut buf,
        &ReportEvent::ExpectationChecks {
            count: expectations.expectation_checks,
        },
    )?;

    push_json_line(
        &mut buf,
        &ReportEvent::Outcome {
            outcome: outcome.to_string(),
        },
    )?;

    f.write_all(buf.as_bytes()).map_err(|e| {
        format!(
            "failed while writing run report {}: {e}",
            report_path.display()
        )
    })
}

#[derive(Default)]
pub struct ParsedReport {
    pub schema: Option<String>,
    pub warning_codes: Vec<String>,
    pub expected_stdout: Option<String>,
    pub expected_stderr: Option<String>,
    pub expected_exit: Option<u8>,
    pub expect_test_failure: bool,
    pub expected_warnings: Vec<String>,
    pub outcome: Option<String>,
}

pub fn parse_run_report(report_path: &Path) -> Result<ParsedReport, String> {
    let content = fs::read_to_string(report_path)
        .map_err(|e| format!("Could not read run report {}: {e}", report_path.display()))?;
    let mut parsed = ParsedReport::default();
    let mut stage = 0u8; // 0: expect schema, 1: diagnostics, 2: after expectations, 3: after expectation_checks, 4: after outcome

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if stage == 0 {
            let header: SchemaHeader = serde_json::from_str(trimmed)
                .map_err(|e| format!("first run report line invalid schema header: {e}"))?;
            if header.schema != REPORT_SCHEMA {
                return Err(format!(
                    "Report schema mismatch: expected '{REPORT_SCHEMA}', got '{}'",
                    header.schema
                ));
            }
            parsed.schema = Some(header.schema);
            stage = 1;
            continue;
        }

        let event: ReportEvent = serde_json::from_str(trimmed)
            .map_err(|e| format!("invalid run report event: {e}"))?;
        match (stage, event) {
            (1, ReportEvent::Diagnostic { kind, code, .. }) => {
                if kind == "warning" {
                    let code =
                        code.ok_or_else(|| "warning diagnostic missing string code".to_string())?;
                    parsed.warning_codes.push(code);
                }
            }
            (
                1,
                ReportEvent::Expectations {
                    expected_stdout,
                    expected_stderr,
                    expected_exit,
                    expect_test_failure,
                    expected_warnings,
                },
            ) => {
                parsed.expected_stdout = expected_stdout;
                parsed.expected_stderr = expected_stderr;
                parsed.expected_exit = expected_exit;
                parsed.expect_test_failure = expect_test_failure;
                parsed.expected_warnings = expected_warnings;
                stage = 2;
            }
            (2, ReportEvent::ExpectationChecks { .. }) => {
                stage = 3;
            }
            (3, ReportEvent::Outcome { outcome }) => {
                parsed.outcome = Some(outcome);
                stage = 4;
            }
            (stage, other) => {
                return Err(format!(
                    "unexpected or out-of-order run report event {other:?} at stage {stage}"
                ));
            }
        }
    }

    if stage != 4 || parsed.schema.is_none() || parsed.outcome.is_none() {
        return Err("incomplete run report".to_string());
    }
    Ok(parsed)
}

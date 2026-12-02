use std::cell::RefCell;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::rc::Rc;

use chirp::diag::json_quote;
use chirp::syntax::{ast, format_text, lex, parse, ModuleId};
use chirp::{Engine, EngineConfig, Expectations, RunPhase, SourceMap, Span, StdIo, TrapKind};

mod test_cmd;

const LLM_GUIDE: &str = include_str!("../docs/llm_guide.md");

struct CliArgs {
    file: Option<PathBuf>,
    eval_expr: Option<String>,
    dump_tokens: bool,
    dump_ast: bool,
    no_boot: bool,
    boot_dir: Option<PathBuf>,
    lib_dir: Option<PathBuf>,
    proof_budget: Option<usize>,
    max_depth: Option<usize>,
    test: bool,
    run_report: Option<PathBuf>,
    script_args: Vec<String>,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut args = env::args().skip(1);
    let mut out = CliArgs {
        file: None,
        eval_expr: None,
        dump_tokens: false,
        dump_ast: false,
        no_boot: false,
        boot_dir: None,
        lib_dir: None,
        proof_budget: None,
        max_depth: None,
        test: false,
        run_report: None,
        script_args: Vec::new(),
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--" => {
                out.script_args.extend(args);
                break;
            }
            "-h" | "--help" => {
                print_usage();
                process::exit(0);
            }
            "-V" | "--version" => {
                println!("chirp {}", env!("CARGO_PKG_VERSION"));
                process::exit(0);
            }
            "--llm-man" => {
                print!("{LLM_GUIDE}");
                process::exit(0);
            }
            "--tokens" => out.dump_tokens = true,
            "--ast-dump" => out.dump_ast = true,
            "--no-boot" => out.no_boot = true,
            "--test" => out.test = true,
            "--run-report" => {
                let val = args
                    .next()
                    .ok_or_else(|| "missing argument for --run-report".to_string())?;
                out.run_report = Some(PathBuf::from(val));
            }

            "-e" | "--eval" => {
                let val = args
                    .next()
                    .ok_or_else(|| format!("missing argument for {arg}"))?;
                out.eval_expr = Some(val);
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

            "--proof-budget" => {
                let val = args
                    .next()
                    .ok_or_else(|| "missing argument for --proof-budget".to_string())?;
                let parsed = val
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --proof-budget value: {val}"))?;
                out.proof_budget = Some(parsed);
            }

            "--max-depth" => {
                let val = args
                    .next()
                    .ok_or_else(|| "missing argument for --max-depth".to_string())?;
                let parsed = val
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --max-depth value: {val}"))?;
                out.max_depth = Some(parsed);
            }

            _ if arg.starts_with('-') => {
                return Err(format!("unknown option: {arg}"));
            }
            _ => {
                if out.file.is_some() {
                    return Err(format!("unexpected extra positional argument: {arg}"));
                }
                out.file = Some(PathBuf::from(arg));
            }
        }
    }

    if out.file.is_none() && out.eval_expr.is_none() {
        return Err("expected a Chirp source file or -e <code>".to_string());
    }
    if out.file.is_some() && out.eval_expr.is_some() {
        return Err("cannot specify both a file and -e <code>".to_string());
    }
    if out.run_report.is_some() && (out.dump_tokens || out.dump_ast) {
        return Err("cannot combine --run-report with --tokens or --ast-dump".to_string());
    }

    Ok(out)
}

fn print_usage() {
    eprintln!(
        "Usage: chirp [OPTIONS] <file> [-- <arg>...]\n\
         \x20      chirp [OPTIONS] -e <code> [-- <arg>...]\n\
         \x20      chirp fmt [OPTIONS] <file>... | - | -e <code>\n\
         \x20      chirp test [OPTIONS] [<path>...]\n\
         \n\
         Options:\n\
         \x20 -e, --eval <code>      Execute inline Chirp source\n\
         \x20 --test                 Enable test harness directives (`_expect*`, `_inject_stdin`, `_replace_args`)\n\
         \x20 --run-report <path>    Write JSONL run report (`chirp-run-report/v4`) to <path>\n\
         \x20 --tokens               Print lexed token stream and exit\n\
         \x20 --ast-dump             Print parsed AST and exit\n\
         \x20 --no-boot              Skip loading bootstrap files\n\
         \x20 --boot-dir <path>      Override bootstrap directory (or CHIRP_BOOT_DIR)\n\
         \x20 --lib-dir <path>       Override stdlib/library root (or CHIRP_LIB_DIR)\n\
         \x20 --proof-budget <n>     Set optional proof budget\n\
         \x20 --max-depth <n>        Set maximum call depth\n\
         \x20 --llm-man              Print condensed LLM reference manual and exit\n\
         \x20 -V, --version          Print version and exit\n\
         \x20 -h, --help             Show this help message"
    );
}

fn print_fmt_usage() {
    eprintln!(
        "Usage: chirp fmt [OPTIONS] <file>... | - | -e <code>\n\
         \n\
         Canonicalize transient `_`-prefixed ASCII operators to Unicode.\n\
         \n\
         Options:\n\
         \x20 --check                Check if inputs are already canonical without modifying files\n\
         \x20 -e, --eval <code>      Format inline Chirp source to stdout\n\
         \x20 -                      Read Chirp source from stdin and write to stdout\n\
         \x20 -h, --help             Show this help message"
    );
}

struct FmtArgs {
    check: bool,
    eval_expr: Option<String>,
    stdin: bool,
    files: Vec<PathBuf>,
}

fn parse_fmt_args(args: impl Iterator<Item = String>) -> Result<FmtArgs, String> {
    let mut args = args.peekable();
    let mut out = FmtArgs {
        check: false,
        eval_expr: None,
        stdin: false,
        files: Vec::new(),
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_fmt_usage();
                process::exit(0);
            }
            "--check" => out.check = true,
            "-e" | "--eval" => {
                let val = args
                    .next()
                    .ok_or_else(|| format!("missing argument for {arg}"))?;
                out.eval_expr = Some(val);
            }

            "-" => out.stdin = true,
            _ if arg.starts_with('-') => {
                return Err(format!("unknown option for fmt: {arg}"));
            }
            _ => out.files.push(PathBuf::from(arg)),
        }
    }

    let source_modes = usize::from(out.eval_expr.is_some())
        + usize::from(out.stdin)
        + usize::from(!out.files.is_empty());
    if source_modes == 0 {
        return Err("expected <file>..., `-`, or -e <code>".to_string());
    }
    if source_modes > 1 {
        return Err("cannot combine <file>..., `-`, and -e <code>".to_string());
    }

    Ok(out)
}

fn run_fmt(args: impl Iterator<Item = String>) {
    let cli = match parse_fmt_args(args) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("error: {msg}");
            print_fmt_usage();
            process::exit(2);
        }
    };

    if cli.eval_expr.is_some() || cli.stdin {
        let (name, src) = if let Some(code) = cli.eval_expr {
            ("<eval>".to_string(), code)
        } else {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                eprintln!("error: could not read stdin: {e}");
                process::exit(1);
            }
            ("<stdin>".to_string(), buf)
        };

        let mut sm = SourceMap::new();
        let fid = sm.add_file(&name, None, &src);
        let formatted = match format_text(fid, &src) {
            Ok(s) => s,
            Err(trap) => {
                eprintln!("{}", trap.render(&sm));
                process::exit(1);
            }
        };

        if cli.check {
            if formatted != src {
                eprintln!("{name}");
                process::exit(1);
            }
            return;
        }

        if let Err(e) = io::stdout().write_all(formatted.as_bytes()) {
            eprintln!("error: failed writing stdout: {e}");
            process::exit(1);
        }
        return;
    }

    let mut has_error = false;
    let mut needs_format = false;

    for path in &cli.files {
        let src = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: could not read {}: {e}", path.display());
                has_error = true;
                continue;
            }
        };

        let mut sm = SourceMap::new();
        let name = path.display().to_string();
        let fid = sm.add_file(&name, None, &src);
        let formatted = match format_text(fid, &src) {
            Ok(s) => s,
            Err(trap) => {
                eprintln!("{}", trap.render(&sm));
                has_error = true;
                continue;
            }
        };

        if formatted != src {
            if cli.check {
                eprintln!("{}", path.display());
                needs_format = true;
            } else if let Err(e) = fs::write(path, formatted.as_bytes()) {
                eprintln!("error: could not write {}: {e}", path.display());
                has_error = true;
            }
        }
    }

    if has_error || needs_format {
        process::exit(1);
    }
}

struct ReportDiagnostic {
    phase: &'static str,
    kind: String,
    code: Option<String>,
    message: String,
    file: String,
    span: Option<Span>,
}

fn format_report_span(span: Option<Span>, sources: Option<&SourceMap>) -> String {
    let (Some(sp), Some(sm)) = (span, sources) else {
        return "null".to_string();
    };
    let Some(file) = sm.get(sp.file) else {
        return "null".to_string();
    };
    let (start_line, start_col) = file.line_col(sp.start);
    let (end_line, end_col) = file.line_col(sp.end);
    format!(
        "{{\"start\": {{\"line\": {start_line}, \"column\": {start_col}}}, \"end\": {{\"line\": {end_line}, \"column\": {end_col}}}}}"
    )
}

fn write_run_report(
    report_path: &Path,
    diagnostics: &[ReportDiagnostic],
    sources: Option<&SourceMap>,
    expectations: &Expectations,
    outcome: &str,
) -> Result<(), String> {
    let mut f = fs::File::create(report_path)
        .map_err(|e| format!("could not write run report {}: {e}", report_path.display()))?;

    let mut buf = String::new();
    buf.push_str("{\"schema\": \"chirp-run-report/v4\"}\n");
    for d in diagnostics {
        let code_json = d
            .code
            .as_deref()
            .map(json_quote)
            .unwrap_or_else(|| "null".to_string());
        let span_json = format_report_span(d.span, sources);
        buf.push_str(&format!(
            "{{\"event\": \"diagnostic\", \"phase\": {}, \"kind\": {}, \"code\": {code_json}, \"message\": {}, \"file\": {}, \"span\": {span_json}}}\n",
            json_quote(d.phase),
            json_quote(&d.kind),
            json_quote(&d.message),
            json_quote(&d.file),
        ));
    }

    let exp_stdout = expectations
        .expected_stdout
        .as_deref()
        .map(json_quote)
        .unwrap_or_else(|| "null".to_string());
    let exp_stderr = expectations
        .expected_stderr
        .as_deref()
        .map(json_quote)
        .unwrap_or_else(|| "null".to_string());
    let exp_exit = expectations
        .expected_exit
        .map(|c| c.to_string())
        .unwrap_or_else(|| "null".to_string());
    let exp_xfail = if expectations.expect_test_failure {
        "true"
    } else {
        "false"
    };
    let exp_warnings = expectations
        .expected_warnings
        .iter()
        .map(|w| json_quote(w))
        .collect::<Vec<_>>()
        .join(", ");
    buf.push_str(&format!(
        "{{\"event\": \"expectations\", \"expected_stdout\": {exp_stdout}, \"expected_stderr\": {exp_stderr}, \"expected_exit\": {exp_exit}, \"expect_test_failure\": {exp_xfail}, \"expected_warnings\": [{exp_warnings}]}}\n"
    ));
    buf.push_str(&format!(
        "{{\"event\": \"expectation_checks\", \"count\": {}}}\n",
        expectations.expectation_checks
    ));
    buf.push_str(&format!(
        "{{\"event\": \"outcome\", \"outcome\": {}}}\n",
        json_quote(outcome)
    ));

    f.write_all(buf.as_bytes()).map_err(|e| {
        format!(
            "failed while writing run report {}: {e}",
            report_path.display()
        )
    })
}

fn main() {
    match env::args().nth(1).as_deref() {
        Some("fmt") => {
            run_fmt(env::args().skip(2));
            return;
        }
        Some("test") => {
            test_cmd::run_test_cmd(env::args().skip(2));
            return;
        }
        _ => {}
    }

    let cli = match parse_args() {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("error: {msg}");
            print_usage();
            process::exit(2);
        }
    };

    if cli.dump_tokens || cli.dump_ast {
        let (name, src) = if let Some(code) = cli.eval_expr {
            ("<eval>".to_string(), code)
        } else if let Some(path) = cli.file {
            match fs::read_to_string(&path) {
                Ok(s) => (path.display().to_string(), s),
                Err(e) => {
                    eprintln!("error: could not read {}: {e}", path.display());
                    process::exit(1);
                }
            }
        } else {
            unreachable!()
        };

        let mut sm = SourceMap::new();
        let fid = sm.add_file(&name, None, &src);
        let tokens = match lex(fid, &src) {
            Ok(t) => t,
            Err(trap) => {
                eprintln!("{}", trap.render(&sm));
                process::exit(1);
            }
        };
        if cli.dump_tokens {
            for tok in &tokens {
                println!("{:?} {:?}", tok.span, tok.kind);
            }
            return;
        }
        let module = match parse(ModuleId(0), &tokens) {
            Ok(m) => m,
            Err(trap) => {
                eprintln!("{}", trap.render(&sm));
                process::exit(1);
            }
        };
        print!("{}", ast::dump_ast(&module));
        return;
    }

    let mut cfg = EngineConfig::from_env();
    if cli.no_boot {
        cfg.load_boot = false;
    }
    if let Some(dir) = cli.lib_dir {
        let boot_candidate = dir.join("boot");
        if cli.boot_dir.is_none() && cfg.boot_dir.is_none() && boot_candidate.is_dir() {
            cfg.boot_dir = Some(boot_candidate);
        }
        cfg.search_paths.insert(0, dir.clone());
        cfg.library_root = Some(dir);
    }
    if let Some(dir) = cli.boot_dir {
        cfg.boot_dir = Some(dir);
    }
    if let Some(budget) = cli.proof_budget {
        cfg.proof_budget = budget;
    }
    if let Some(depth) = cli.max_depth {
        cfg.max_call_depth = depth;
    }
    cfg.testing_enabled = cli.test;
    cfg.args = cli.script_args;

    let io = Rc::new(RefCell::new(StdIo::new()));
    let mut engine = match Engine::new(cfg, io) {
        Ok(e) => e,
        Err(trap) => {
            eprintln!("{trap}");
            if let Some(report_path) = &cli.run_report {
                let diag = ReportDiagnostic {
                    phase: "boot",
                    kind: trap.kind.to_string(),
                    code: None,
                    message: trap.message.clone(),
                    file: String::new(),
                    span: trap.span,
                };
                if let Err(err) = write_run_report(
                    report_path,
                    &[diag],
                    None,
                    &Expectations::default(),
                    "boot_failure",
                ) {
                    eprintln!("error: {err}");
                }
            }
            process::exit(1);
        }
    };

    let target_name = cli
        .file
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "<eval>".to_string());

    let run_res = match &cli.file {
        Some(path) => engine.run_file_phased(path),
        None => engine.eval_source_phased("<eval>", cli.eval_expr.as_deref().unwrap()),
    };

    let mut diagnostics = Vec::new();
    for w in engine.warnings() {
        if cli.run_report.is_none() {
            eprintln!("{}", w.render(engine.sources()));
        }
        let warn_file = w
            .span
            .and_then(|sp| engine.sources().get(sp.file))
            .map(|f| f.name.clone())
            .unwrap_or_else(|| target_name.clone());
        diagnostics.push(ReportDiagnostic {
            phase: w.phase,
            kind: "warning".to_string(),
            code: Some(w.code.clone()),
            message: w.message.clone(),
            file: warn_file,
            span: w.span,
        });
    }

    let (outcome_str, exit_code) = match run_res {
        Ok(outcome) => {
            if let Some(val) = outcome.last_value {
                println!("{val}");
            }
            ("success", i32::from(outcome.exit_code.unwrap_or(0)))
        }

        Err(pe) => {
            eprintln!("{}", pe.trap.render(engine.sources()));
            let diag_file = pe
                .trap
                .span
                .and_then(|sp| engine.sources().get(sp.file))
                .map(|f| f.name.clone())
                .unwrap_or_else(|| target_name.clone());

            let (phase_str, outcome_str, code) = match (pe.phase, pe.trap.kind) {
                (RunPhase::Boot, _) => ("boot", "boot_failure", 1),
                (RunPhase::Load, _) => ("load", "load_failure", 1),
                (RunPhase::Syntax, _) => ("syntax", "syntax_failure", 1),
                (RunPhase::Eval, TrapKind::Error) => ("eval", "error", 1),
                (RunPhase::Eval, TrapKind::Panic) => ("eval", "panic", 101),
                (RunPhase::Eval, TrapKind::ExpectationFailure) => {
                    ("eval", "expectation_failure", 1)
                }
            };

            diagnostics.push(ReportDiagnostic {
                phase: phase_str,
                kind: pe.trap.kind.to_string(),
                code: None,
                message: pe.trap.message,
                file: diag_file,
                span: pe.trap.span,
            });
            (outcome_str, code)
        }
    };

    if let Some(report_path) = &cli.run_report {
        if let Err(err) = write_run_report(
            report_path,
            &diagnostics,
            Some(engine.sources()),
            engine.expectations(),
            outcome_str,
        ) {
            eprintln!("error: {err}");
            process::exit(1);
        }
    }

    if exit_code != 0 {
        process::exit(exit_code);
    }
}

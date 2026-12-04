use std::cell::RefCell;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::rc::Rc;

use chirp::syntax::{ast, format_text, lex, parse, ModuleId};
use chirp::{Engine, EngineConfig, Expectations, RunPhase, SourceMap, StdIo, TrapKind};
use clap::error::ErrorKind;
use clap::{Args, CommandFactory, Parser, Subcommand};

mod run_report;
mod test_cmd;

use run_report::{write_run_report, ReportDiagnostic};

const LLM_GUIDE: &str = include_str!("../docs/llm_guide.md");

#[derive(Debug, Parser)]
#[command(
    name = "chirp",
    version,
    about = "Dynamic Chirp interpreter",
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Execute inline Chirp source
    #[arg(
        short = 'e',
        long = "eval",
        value_name = "CODE",
        conflicts_with = "file"
    )]
    eval_expr: Option<String>,

    /// Enable test harness directives (`_expect*`, `_inject_stdin`, `_replace_args`)
    #[arg(long)]
    test: bool,

    /// Write JSONL run report (`chirp-run-report/v4`) to <PATH>
    #[arg(
        long,
        value_name = "PATH",
        conflicts_with_all = ["dump_tokens", "dump_ast"]
    )]
    run_report: Option<PathBuf>,

    /// Print lexed token stream and exit
    #[arg(long = "tokens")]
    dump_tokens: bool,

    /// Print parsed AST and exit
    #[arg(long = "ast-dump")]
    dump_ast: bool,

    /// Skip loading bootstrap files
    #[arg(long)]
    no_boot: bool,

    /// Override bootstrap directory (or CHIRP_BOOT_DIR)
    #[arg(long, value_name = "PATH")]
    boot_dir: Option<PathBuf>,

    /// Override stdlib/library root (or CHIRP_LIB_DIR)
    #[arg(long, value_name = "PATH")]
    lib_dir: Option<PathBuf>,

    /// Set optional proof budget
    #[arg(long, value_name = "N")]
    proof_budget: Option<usize>,

    /// Set maximum call depth
    #[arg(long, value_name = "N")]
    max_depth: Option<usize>,

    /// Print condensed LLM reference manual and exit
    #[arg(long)]
    llm_man: bool,

    /// Chirp source file to execute
    #[arg(value_name = "FILE")]
    file: Option<PathBuf>,

    /// Script arguments passed after `--`
    #[arg(last = true, value_name = "ARG")]
    script_args: Vec<String>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Canonicalize transient `_`-prefixed ASCII operators to Unicode
    Fmt(FmtArgs),
    /// Run self-contained `.chirp` test files
    Test(test_cmd::TestArgs),
}

#[derive(Debug, Args)]
struct FmtArgs {
    /// Check if inputs are already canonical without modifying files
    #[arg(long)]
    check: bool,

    /// Format inline Chirp source to stdout
    #[arg(short = 'e', long = "eval", value_name = "CODE")]
    eval_expr: Option<String>,

    /// Chirp source files to format, or `-` to read from stdin
    #[arg(value_name = "FILE")]
    files: Vec<PathBuf>,
}

fn run_fmt(cli: FmtArgs) {
    let has_stdin = cli.files.iter().any(|p| p == Path::new("-"));
    let real_files: Vec<PathBuf> = cli
        .files
        .into_iter()
        .filter(|p| p != Path::new("-"))
        .collect();

    let source_modes = usize::from(cli.eval_expr.is_some())
        + usize::from(has_stdin)
        + usize::from(!real_files.is_empty());
    if source_modes == 0 {
        Cli::command()
            .error(
                ErrorKind::MissingRequiredArgument,
                "expected <file>..., `-`, or -e <code>",
            )
            .exit();
    }
    if source_modes > 1 {
        Cli::command()
            .error(
                ErrorKind::ArgumentConflict,
                "cannot combine <file>..., `-`, and -e <code>",
            )
            .exit();
    }

    if cli.eval_expr.is_some() || has_stdin {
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

    for path in &real_files {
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

fn main() {
    let cli = Cli::parse();

    if let Some(cmd) = cli.command {
        match cmd {
            Commands::Fmt(fmt_args) => run_fmt(fmt_args),
            Commands::Test(test_args) => test_cmd::run_test_cmd(test_args),
        }
        return;
    }

    if cli.llm_man {
        print!("{LLM_GUIDE}");
        return;
    }

    if cli.file.is_none() && cli.eval_expr.is_none() {
        Cli::command()
            .error(
                ErrorKind::MissingRequiredArgument,
                "expected a Chirp source file or -e <code>",
            )
            .exit();
    }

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
    cfg.program_file = cli.file.as_ref().map(|p| p.display().to_string());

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

use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;
use std::rc::Rc;

use chirp::syntax::{ast, lex, parse, ModuleId};
use chirp::{Engine, EngineConfig, SourceMap, StdIo, TrapKind};

struct CliArgs {
    file: Option<PathBuf>,
    eval_expr: Option<String>,
    dump_tokens: bool,
    dump_ast: bool,
    no_boot: bool,
    boot_dir: Option<PathBuf>,
    proof_budget: Option<usize>,
    max_depth: Option<usize>,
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
        proof_budget: None,
        max_depth: None,
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                process::exit(0);
            }
            "--tokens" => out.dump_tokens = true,
            "--ast-dump" => out.dump_ast = true,
            "--no-boot" => out.no_boot = true,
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

    Ok(out)
}

fn print_usage() {
    eprintln!(
        "Usage: chirp [OPTIONS] <file> | -e <code>\n\
         \n\
         Options:\n\
         \x20 -e, --eval <code>      Execute inline Chirp source\n\
         \x20 --tokens               Print lexed token stream and exit\n\
         \x20 --ast-dump             Print parsed AST and exit\n\
         \x20 --no-boot              Skip loading lib/chirp/boot/\n\
         \x20 --boot-dir <path>      Override bootstrap directory\n\
         \x20 --proof-budget <n>     Set optional proof budget\n\
         \x20 --max-depth <n>        Set maximum call depth\n\
         \x20 -h, --help             Show this help message"
    );
}

fn main() {
    let cli = match parse_args() {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("error: {msg}");
            print_usage();
            process::exit(2);
        }
    };

    let mut cfg = EngineConfig::default();
    if cli.no_boot {
        cfg.load_boot = false;
    }
    if let Some(dir) = cli.boot_dir {
        cfg.boot_dir = dir;
    }
    if let Some(budget) = cli.proof_budget {
        cfg.proof_budget = budget;
    }
    if let Some(depth) = cli.max_depth {
        cfg.max_call_depth = depth;
    }

    let (name, src, file_path) = if let Some(code) = cli.eval_expr {
        ("<eval>".to_string(), code, None)
    } else if let Some(path) = cli.file {
        match fs::read_to_string(&path) {
            Ok(s) => (path.display().to_string(), s, Some(path)),
            Err(e) => {
                eprintln!("error: could not read {}: {e}", path.display());
                process::exit(1);
            }
        }
    } else {
        unreachable!()
    };

    if cli.dump_tokens || cli.dump_ast {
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

    let io = Rc::new(RefCell::new(StdIo));
    let mut engine = match Engine::new(cfg, io) {
        Ok(e) => e,
        Err(trap) => {
            eprintln!("{trap}");
            process::exit(1);
        }
    };

    let run_res = match file_path {
        Some(path) => engine.run_file(&path),
        None => engine.eval_source(&name, &src),
    };
    match run_res {
        Ok(outcome) => {
            if let Some(val) = outcome.last_value {
                println!("{val}");
            }
        }
        Err(trap) => {
            eprintln!("{}", trap.render(engine.sources()));
            let code = match trap.kind {
                TrapKind::Error => 1,
                TrapKind::Panic => 101,
            };
            process::exit(code);
        }
    }
}

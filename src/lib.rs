pub mod boot;
pub mod diag;
pub mod eval;
pub mod model;
pub mod syntax;

use std::cell::RefCell;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub use diag::{SourceMap, Trap, TrapKind};
use eval::{Completion, Evaluator};
use syntax::{lex, parse};

/// Abstraction over host standard I/O used by `_print`, `_write`, and `_input`.
pub trait IoHandler {
    fn print(&mut self, text: &str);
    fn write(&mut self, text: &str);
    fn input(&mut self) -> Result<String, String>;
}

/// Default host I/O handler backed by process stdout/stdin.
#[derive(Debug, Default)]
pub struct StdIo;

impl IoHandler for StdIo {
    fn print(&mut self, text: &str) {
        println!("{text}");
    }

    fn write(&mut self, text: &str) {
        print!("{text}");
        let _ = io::stdout().flush();
    }

    fn input(&mut self) -> Result<String, String> {
        let stdin = io::stdin();
        let mut line = String::new();
        stdin
            .lock()
            .read_line(&mut line)
            .map_err(|e| format!("failed to read from stdin: {e}"))?;
        if line.ends_with('\n') {
            line.pop();
            if line.ends_with('\r') {
                line.pop();
            }
        }
        Ok(line)
    }
}

/// Deterministic in-memory I/O handler for tests and embedding.
#[derive(Debug, Default, Clone)]
pub struct CapturedIo {
    pub stdout: String,
    pub stdin_lines: Vec<String>,
    stdin_cursor: usize,
}

impl CapturedIo {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_stdin(lines: Vec<String>) -> Self {
        Self {
            stdout: String::new(),
            stdin_lines: lines,
            stdin_cursor: 0,
        }
    }
}

impl IoHandler for CapturedIo {
    fn print(&mut self, text: &str) {
        self.stdout.push_str(text);
        self.stdout.push('\n');
    }

    fn write(&mut self, text: &str) {
        self.stdout.push_str(text);
    }

    fn input(&mut self) -> Result<String, String> {
        if self.stdin_cursor < self.stdin_lines.len() {
            let line = self.stdin_lines[self.stdin_cursor].clone();
            self.stdin_cursor += 1;
            Ok(line)
        } else {
            Ok(String::new())
        }
    }
}

/// Configuration for creating a Chirp [`Engine`].
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub boot_dir: PathBuf,
    pub load_boot: bool,
    pub proof_budget: usize,
    pub max_call_depth: usize,
    pub search_paths: Vec<PathBuf>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        let default_boot = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("lib")
            .join("chirp")
            .join("boot");
        Self {
            boot_dir: default_boot,
            load_boot: true,
            proof_budget: 256,
            max_call_depth: 512,
            search_paths: Vec::new(),
        }
    }
}

/// Result of executing a Chirp module or snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    pub last_value: Option<String>,
}

/// The Dynamic Chirp execution engine.
pub struct Engine {
    pub evaluator: Evaluator,
}

impl Engine {
    pub fn new(config: EngineConfig, io: Rc<RefCell<dyn IoHandler>>) -> Result<Self, Trap> {
        let load_boot = config.load_boot;
        let boot_dir = config.boot_dir.clone();
        let mut evaluator = Evaluator::new(config, io);
        if load_boot {
            boot::load_bootstrap(&mut evaluator, &boot_dir)?;
        }
        Ok(Self { evaluator })
    }

    pub fn sources(&self) -> &SourceMap {
        &self.evaluator.sources
    }

    pub fn seed_core_prelude(&mut self) {
        self.evaluator.seed_core_prelude();
    }

    pub fn eval_source(&mut self, name: &str, src: &str) -> Result<RunOutcome, Trap> {
        let file = self.evaluator.sources.add_file(name, None, src);
        let tokens = lex(file, src)?;
        let mod_id = self.evaluator.alloc_module_id();
        let module = parse(mod_id, &tokens)?;
        match self.evaluator.eval_module(&module) {
            Ok(Completion::Value(v)) => Ok(RunOutcome {
                last_value: Some(v.to_string()),
            }),
            Ok(Completion::NoValue) => Ok(RunOutcome { last_value: None }),
            Err(sig) => Err(self.evaluator.finish_trap(sig)),
        }
    }

    pub fn run_file(&mut self, path: &Path) -> Result<RunOutcome, Trap> {
        let src = fs::read_to_string(path).map_err(|e| {
            Trap::error(format!("could not read {}: {e}", path.display()), None)
        })?;
        let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(parent) = canon.parent() {
            self.evaluator.current_dir.push(parent.to_path_buf());
        }
        let file = self
            .evaluator
            .sources
            .add_file(path.display().to_string(), Some(canon), &src);
        let res = (|| {
            let tokens = lex(file, &src)?;
            let mod_id = self.evaluator.alloc_module_id();
            let module = parse(mod_id, &tokens)?;
            match self.evaluator.eval_module(&module) {
                Ok(Completion::Value(v)) => Ok(RunOutcome {
                    last_value: Some(v.to_string()),
                }),
                Ok(Completion::NoValue) => Ok(RunOutcome { last_value: None }),
                Err(sig) => Err(self.evaluator.finish_trap(sig)),
            }
        })();
        if path.parent().is_some() || res.is_ok() || res.is_err() {
            self.evaluator.current_dir.pop();
        }
        res
    }

    pub fn freeze(&mut self) -> model::FrozenWorld {
        self.evaluator.freeze()
    }
}

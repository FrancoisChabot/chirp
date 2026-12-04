pub mod boot;
pub mod diag;
pub mod eval;
pub mod ffi;
pub mod ir;
pub mod model;
pub mod syntax;

use std::cell::RefCell;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub use diag::{SourceMap, Span, Trap, TrapKind, Warning};
use eval::{Completion, Evaluator};
use syntax::{lex, parse};

/// Abstraction over host standard I/O used by `std/io`, `--no-boot` core tests, and `_inject_stdin`.
pub trait IoHandler {
    fn print(&mut self, text: &str);
    fn write(&mut self, text: &str);
    fn eprint(&mut self, text: &str);
    fn ewrite(&mut self, text: &str);
    fn input(&mut self) -> Result<String, String>;
    fn read_all(&mut self) -> Result<String, String>;
    fn inject_stdin(&mut self, _text: &str) {}
}

#[derive(Debug, Default, Clone)]
struct InjectedStdin {
    has_injected: bool,
    buf: String,
    cursor: usize,
}

impl InjectedStdin {
    fn push(&mut self, text: &str) {
        self.has_injected = true;
        self.buf.push_str(text);
    }

    fn next_line(&mut self) -> Option<String> {
        if !self.has_injected {
            return None;
        }
        if self.cursor >= self.buf.len() {
            return Some(String::new());
        }
        let rest = &self.buf[self.cursor..];
        let line = match rest.find('\n') {
            Some(idx) => {
                self.cursor += idx + 1;
                let s = &rest[..idx];
                s.strip_suffix('\r').unwrap_or(s)
            }

            None => {
                self.cursor = self.buf.len();
                rest.strip_suffix('\r').unwrap_or(rest)
            }
        };
        Some(line.to_string())
    }

    fn read_all(&mut self) -> Option<String> {
        if !self.has_injected {
            return None;
        }
        let rest = self.buf[self.cursor..].to_string();
        self.cursor = self.buf.len();
        Some(rest)
    }
}

/// Default host I/O handler backed by process stdout/stderr/stdin (with optional `_inject_stdin` buffer).
#[derive(Debug, Default)]
pub struct StdIo {
    injected: InjectedStdin,
}

impl StdIo {
    pub fn new() -> Self {
        Self::default()
    }
}

impl IoHandler for StdIo {
    fn print(&mut self, text: &str) {
        println!("{text}");
    }

    fn write(&mut self, text: &str) {
        print!("{text}");
        let _ = io::stdout().flush();
    }

    fn eprint(&mut self, text: &str) {
        eprintln!("{text}");
    }

    fn ewrite(&mut self, text: &str) {
        eprint!("{text}");
        let _ = io::stderr().flush();
    }

    fn input(&mut self) -> Result<String, String> {
        if let Some(line) = self.injected.next_line() {
            return Ok(line);
        }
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

    fn read_all(&mut self) -> Result<String, String> {
        if let Some(text) = self.injected.read_all() {
            return Ok(text);
        }
        let stdin = io::stdin();
        let mut out = String::new();
        stdin
            .lock()
            .read_to_string(&mut out)
            .map_err(|e| format!("failed to read from stdin: {e}"))?;
        Ok(out)
    }

    fn inject_stdin(&mut self, text: &str) {
        self.injected.push(text);
    }
}

/// Deterministic in-memory I/O handler for tests and embedding.
#[derive(Debug, Default, Clone)]
pub struct CapturedIo {
    pub stdout: String,
    pub stderr: String,
    pub stdin_lines: Vec<String>,
    stdin_cursor: usize,
    injected: InjectedStdin,
}

impl CapturedIo {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_stdin(lines: Vec<String>) -> Self {
        Self {
            stdout: String::new(),
            stderr: String::new(),
            stdin_lines: lines,
            stdin_cursor: 0,
            injected: InjectedStdin::default(),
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

    fn eprint(&mut self, text: &str) {
        self.stderr.push_str(text);
        self.stderr.push('\n');
    }

    fn ewrite(&mut self, text: &str) {
        self.stderr.push_str(text);
    }

    fn input(&mut self) -> Result<String, String> {
        if self.stdin_cursor < self.stdin_lines.len() {
            let line = self.stdin_lines[self.stdin_cursor].clone();
            self.stdin_cursor += 1;
            Ok(line)
        } else if let Some(line) = self.injected.next_line() {
            Ok(line)
        } else {
            Ok(String::new())
        }
    }

    fn read_all(&mut self) -> Result<String, String> {
        let mut out = String::new();
        while self.stdin_cursor < self.stdin_lines.len() {
            out.push_str(&self.stdin_lines[self.stdin_cursor]);
            out.push('\n');
            self.stdin_cursor += 1;
        }
        if let Some(rest) = self.injected.read_all() {
            out.push_str(&rest);
        }
        Ok(out)
    }

    fn inject_stdin(&mut self, text: &str) {
        self.injected.push(text);
    }
}

/// Configuration for creating a Chirp [`Engine`].
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Optional filesystem override for `lib/chirp/boot/`. When `None`, the
    /// bootstrap files bundled into the binary are used.
    pub boot_dir: Option<PathBuf>,
    pub load_boot: bool,
    pub proof_budget: usize,
    pub max_call_depth: usize,
    pub search_paths: Vec<PathBuf>,
    /// Optional filesystem override for `std/` modules. When `None` (or when a
    /// `std/...` module is absent from this directory), the standard library
    /// bundled into the binary is used.
    pub library_root: Option<PathBuf>,
    pub entry_base_dir: Option<PathBuf>,
    pub testing_enabled: bool,
    pub args: Vec<String>,
    pub program_file: Option<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            boot_dir: None,
            load_boot: true,
            proof_budget: 256,
            max_call_depth: 64,
            search_paths: Vec::new(),
            library_root: None,
            entry_base_dir: None,
            testing_enabled: false,
            args: Vec::new(),
            program_file: None,
        }
    }
}

impl EngineConfig {
    /// Builds a configuration seeded from standard Chirp environment variables:
    /// - `CHIRP_LIB_DIR`: library root for `std/` (and default `boot/` subdir if present) and module search path.
    /// - `CHIRP_BOOT_DIR`: explicit override for the bootstrap directory.
    /// - `CHIRP_PATH`: OS path-list (`:` on Unix, `;` on Windows) of additional module search directories.
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Some(lib_dir) = std::env::var_os("CHIRP_LIB_DIR").filter(|v| !v.is_empty()) {
            let lib_path = PathBuf::from(lib_dir);
            let boot_candidate = lib_path.join("boot");
            if boot_candidate.is_dir() {
                cfg.boot_dir = Some(boot_candidate);
            }
            cfg.search_paths.push(lib_path.clone());
            cfg.library_root = Some(lib_path);
        }
        if let Some(boot_dir) = std::env::var_os("CHIRP_BOOT_DIR").filter(|v| !v.is_empty()) {
            cfg.boot_dir = Some(PathBuf::from(boot_dir));
        }
        if let Some(chirp_path) = std::env::var_os("CHIRP_PATH").filter(|v| !v.is_empty()) {
            for dir in std::env::split_paths(&chirp_path) {
                if !dir.as_os_str().is_empty() {
                    cfg.search_paths.push(dir);
                }
            }
        }
        cfg
    }
}

/// Recorded dynamic test expectations populated by `05_testing.chirp` directives in `--test` mode.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Expectations {
    pub expected_stdout: Option<String>,
    pub expected_stderr: Option<String>,
    pub expected_exit: Option<u8>,
    pub expect_test_failure: bool,
    pub expected_warnings: Vec<String>,
    pub expectation_checks: usize,
    pub has_expectations: bool,
}

/// Execution phase in which a failure occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunPhase {
    Boot,
    Load,
    Syntax,
    Eval,
}

/// A [`Trap`] annotated with the [`RunPhase`] in which it occurred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseError {
    pub phase: RunPhase,
    pub trap: Trap,
}

/// Result of executing a Chirp module or snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    pub last_value: Option<String>,
    pub exit_code: Option<u8>,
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
            boot::load_bootstrap(&mut evaluator, boot_dir.as_deref())?;
        }
        Ok(Self { evaluator })
    }

    pub fn sources(&self) -> &SourceMap {
        &self.evaluator.sources
    }

    pub fn expectations(&self) -> &Expectations {
        &self.evaluator.expectations
    }

    pub fn warnings(&self) -> &[Warning] {
        &self.evaluator.warnings
    }

    pub fn emit_warning(
        &mut self,
        phase: &'static str,
        code: impl Into<String>,
        message: impl Into<String>,
        span: Option<Span>,
    ) {
        self.evaluator.emit_warning(phase, code, message, span);
    }

    pub fn seed_core_prelude(&mut self) {
        self.evaluator.seed_core_prelude();
    }

    pub fn eval_source_phased(&mut self, name: &str, src: &str) -> Result<RunOutcome, PhaseError> {
        let file = self.evaluator.sources.add_file(name, None, src);
        let tokens = lex(file, src).map_err(|trap| PhaseError {
            phase: RunPhase::Syntax,
            trap,
        })?;
        let mod_id = self.evaluator.alloc_module_id();
        self.evaluator.modules.register_snippet(file, mod_id);
        let module = parse(mod_id, &tokens).map_err(|trap| PhaseError {
            phase: RunPhase::Syntax,
            trap,
        })?;
        match self.evaluator.eval_module(&module) {
            Ok(Completion::Value(v)) => Ok(RunOutcome {
                last_value: Some(v.to_string()),
                exit_code: None,
            }),
            Ok(Completion::NoValue) => Ok(RunOutcome {
                last_value: None,
                exit_code: None,
            }),
            Err(eval::Signal::Exit(code)) => Ok(RunOutcome {
                last_value: None,
                exit_code: Some(code),
            }),
            Err(sig) => Err(PhaseError {
                phase: RunPhase::Eval,
                trap: self.evaluator.finish_trap(sig),
            }),
        }
    }

    pub fn eval_source(&mut self, name: &str, src: &str) -> Result<RunOutcome, Trap> {
        self.eval_source_phased(name, src).map_err(|e| e.trap)
    }

    pub fn run_file_phased(&mut self, path: &Path) -> Result<RunOutcome, PhaseError> {
        self.evaluator.run_entry_file(path)
    }

    pub fn run_file(&mut self, path: &Path) -> Result<RunOutcome, Trap> {
        self.run_file_phased(path).map_err(|e| e.trap)
    }

    pub fn freeze(&mut self) -> model::FrozenWorld {
        self.evaluator.freeze()
    }
}

use std::fmt;
use std::path::PathBuf;

/// Identifier of a loaded source file in [`SourceMap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub u32);

/// Byte-offset span within a single source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub file: FileId,
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(file: FileId, start: usize, end: usize) -> Self {
        Self { file, start, end }
    }

    pub fn merge(self, other: Span) -> Self {
        debug_assert_eq!(self.file, other.file);
        Self {
            file: self.file,
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// A stored source file and its precomputed line start byte offsets.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub name: String,
    pub path: Option<PathBuf>,
    pub src: String,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(name: impl Into<String>, path: Option<PathBuf>, src: impl Into<String>) -> Self {
        let src = src.into();
        let mut line_starts = vec![0];
        for (idx, byte) in src.bytes().enumerate() {
            if byte == b'\n' || (byte == b'\r' && src.as_bytes().get(idx + 1) != Some(&b'\n')) {
                line_starts.push(idx + 1);
            }
        }
        Self {
            name: name.into(),
            path,
            src,
            line_starts,
        }
    }

    /// Resolves a byte offset into 1-based `(line, column)` (character column).
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let clamped = offset.min(self.src.len());
        let line_idx = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx];
        let slice = &self.src[line_start..clamped];
        let col = slice.chars().count() + 1;
        (line_idx + 1, col)
    }

    /// Returns the source text of the 1-based `line` without trailing newline.
    pub fn line_text(&self, line: usize) -> &str {
        if line == 0 || line > self.line_starts.len() {
            return "";
        }
        let start = self.line_starts[line - 1];
        let end = self
            .line_starts
            .get(line)
            .copied()
            .unwrap_or(self.src.len());
        let text = &self.src[start..end];
        let text = text.strip_suffix('\n').unwrap_or(text);
        text.strip_suffix('\r').unwrap_or(text)
    }
}

/// Registry of all source files loaded during execution.
#[derive(Debug, Default, Clone)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_file(
        &mut self,
        name: impl Into<String>,
        path: Option<PathBuf>,
        src: impl Into<String>,
    ) -> FileId {
        let id = FileId(self.files.len() as u32);
        self.files.push(SourceFile::new(name, path, src));
        id
    }

    pub fn get(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(id.0 as usize)
    }

    pub fn format_location(&self, span: Span) -> String {
        if let Some(f) = self.get(span.file) {
            let (line, col) = f.line_col(span.start);
            format!("{}:{}:{}", f.name, line, col)
        } else {
            format!("<file #{}>:{}", span.file.0, span.start)
        }
    }
}

/// Classification of Dynamic Chirp traps per `docs/spec/00_introduction.md` and the test harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrapKind {
    /// Language rule violation or failed obligation check.
    Error,
    /// Explicit program panic (e.g. `_promise(false)`).
    Panic,
    /// Failed test harness expectation (`_expect(false)` in `--test` mode).
    ExpectationFailure,
}

impl fmt::Display for TrapKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrapKind::Error => write!(f, "error"),
            TrapKind::Panic => write!(f, "panic"),
            TrapKind::ExpectationFailure => write!(f, "expectation failed"),
        }
    }
}

/// Escapes a UTF-8 string as an RFC 8259 JSON string literal (including surrounding quotes).
pub fn json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A call-stack entry captured when a trap is raised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFrame {
    pub name: String,
    pub span: Option<Span>,
}

/// A Dynamic Chirp runtime trap (**error** or **panic**).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trap {
    pub kind: TrapKind,
    pub message: String,
    pub span: Option<Span>,
    pub backtrace: Vec<StackFrame>,
}

impl Trap {
    pub fn error(message: impl Into<String>, span: Option<Span>) -> Self {
        Self {
            kind: TrapKind::Error,
            message: message.into(),
            span,
            backtrace: Vec::new(),
        }
    }

    pub fn panic(message: impl Into<String>, span: Option<Span>) -> Self {
        Self {
            kind: TrapKind::Panic,
            message: message.into(),
            span,
            backtrace: Vec::new(),
        }
    }

    pub fn expectation_failure(message: impl Into<String>, span: Option<Span>) -> Self {
        Self {
            kind: TrapKind::ExpectationFailure,
            message: message.into(),
            span,
            backtrace: Vec::new(),
        }
    }

    pub fn with_backtrace(mut self, backtrace: Vec<StackFrame>) -> Self {
        self.backtrace = backtrace;
        self
    }

    /// Formats the trap with source line context and caret underline.
    pub fn render(&self, sources: &SourceMap) -> String {
        let mut out = format!("{}: {}", self.kind, self.message);
        if let Some(span) = self.span {
            if let Some(file) = sources.get(span.file) {
                let (line, col) = file.line_col(span.start);
                let line_str = file.line_text(line);
                let line_num = line.to_string();
                let pad = " ".repeat(line_num.len());
                let caret_offset = col.saturating_sub(1);
                let span_len = if span.end > span.start {
                    let line_end_col = file.line_col(span.end);
                    if line_end_col.0 == line {
                        line_end_col.1.saturating_sub(col).max(1)
                    } else {
                        line_str.chars().count().saturating_sub(caret_offset).max(1)
                    }
                } else {
                    1
                };
                out.push_str(&format!("\n  --> {}:{}:{}", file.name, line, col));
                out.push_str(&format!("\n  {} |", pad));
                out.push_str(&format!("\n  {} | {}", line_num, line_str));
                out.push_str(&format!(
                    "\n  {} | {}{}",
                    pad,
                    " ".repeat(caret_offset),
                    "^".repeat(span_len)
                ));
            }
        }
        if !self.backtrace.is_empty() {
            out.push_str("\nstack backtrace:");
            for (idx, frame) in self.backtrace.iter().rev().enumerate() {
                if let Some(sp) = frame.span {
                    out.push_str(&format!(
                        "\n  {}: {} ({})",
                        idx,
                        frame.name,
                        sources.format_location(sp)
                    ));
                } else {
                    out.push_str(&format!("\n  {}: {}", idx, frame.name));
                }
            }
        }
        out
    }
}

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind, self.message)
    }
}

impl std::error::Error for Trap {}

/// A non-fatal diagnostic warning emitted during evaluation or analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub phase: &'static str,
    pub code: String,
    pub message: String,
    pub span: Option<Span>,
}

impl Warning {
    pub fn new(
        phase: &'static str,
        code: impl Into<String>,
        message: impl Into<String>,
        span: Option<Span>,
    ) -> Self {
        Self {
            phase,
            code: code.into(),
            message: message.into(),
            span,
        }
    }

    /// Formats the warning for stderr when `--run-report` is not requested.
    pub fn render(&self, sources: &SourceMap) -> String {
        if let Some(span) = self.span {
            format!(
                "{}: warning[{}]: {}",
                sources.format_location(span),
                self.code,
                self.message
            )
        } else {
            format!("warning[{}]: {}", self.code, self.message)
        }
    }
}

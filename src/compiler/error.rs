use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

/// A compiler diagnostic with optional source location information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub message: String,
    pub path: Option<PathBuf>,
    pub line: Option<u32>,
}

/// The error returned by compiler boundaries.
///
/// This is an alias so existing code can use either `Diagnostic` or
/// `CompileError` without having to translate between two error types.
pub type CompileError = Diagnostic;

pub type CompileResult<T> = Result<T, CompileError>;

impl Diagnostic {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            path: None,
            line: None,
        }
    }

    pub fn at(path: impl Into<PathBuf>, line: u32, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            path: Some(path.into()),
            line: Some(line),
        }
    }

    pub fn at_line(line: u32, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            path: None,
            line: Some(line),
        }
    }

    pub fn in_file(path: impl Into<PathBuf>, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            path: Some(path.into()),
            line: None,
        }
    }

    pub fn with_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn with_line(mut self, line: u32) -> Self {
        self.line = Some(line);
        self
    }

    pub fn with_path_if_missing(mut self, path: impl Into<PathBuf>) -> Self {
        if self.path.is_none() {
            self.path = Some(path.into());
        }
        self
    }

    pub fn with_line_if_missing(mut self, line: u32) -> Self {
        if self.line.is_none() {
            self.line = Some(line);
        }
        self
    }

    pub fn source_path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn source_line(&self) -> Option<u32> {
        self.line
    }

    /// Combine diagnostics without discarding their source information.
    ///
    /// A single diagnostic is returned unchanged. For multiple diagnostics,
    /// the first diagnostic supplies the structured location and the complete
    /// formatted diagnostics are included in the display message.
    pub fn from_diagnostics(diagnostics: Vec<Self>) -> Self {
        let mut diagnostics = diagnostics.into_iter();
        let Some(first) = diagnostics.next() else {
            return Self::new("unknown compiler error");
        };

        let remaining: Vec<Self> = diagnostics.collect();
        if remaining.is_empty() {
            return first;
        }

        let count = remaining.len() + 1;
        let details = std::iter::once(&first)
            .chain(remaining.iter())
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");

        Self {
            message: format!("{count} errors:\n{details}"),
            path: first.path,
            line: first.line,
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.path, self.line) {
            (Some(path), Some(line)) => {
                write!(f, "{}:{}: {}", path.display(), line, self.message)
            }
            (Some(path), None) => write!(f, "{}: {}", path.display(), self.message),
            (None, Some(line)) => write!(f, "line {}: {}", line, self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

impl Error for Diagnostic {}

impl From<String> for Diagnostic {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for Diagnostic {
    fn from(message: &str) -> Self {
        Self::new(message)
    }
}

impl From<&String> for Diagnostic {
    fn from(message: &String) -> Self {
        Self::new(message.clone())
    }
}

impl From<std::io::Error> for Diagnostic {
    fn from(error: std::io::Error) -> Self {
        Self::new(error.to_string())
    }
}

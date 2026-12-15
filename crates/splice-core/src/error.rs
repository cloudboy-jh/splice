use std::fmt;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Error {
    pub message: String,
    pub fix: Option<String>,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fix: None,
        }
    }

    pub fn with_fix(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fix: Some(fix.into()),
        }
    }

    pub fn at_path(path: &str, err: Error) -> Self {
        Self {
            message: format!("{path}: {}", err.message),
            fix: err.fix,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub fn io(path: &Path, err: std::io::Error) -> Error {
    Error::with_fix(
        format!("{}: {err}", path.display()),
        "check the path and permissions",
    )
}

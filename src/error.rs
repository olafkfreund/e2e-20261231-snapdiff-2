//! Error type shared across snapdiff.

use std::fmt;
use std::path::PathBuf;

/// All errors snapdiff can produce. Messages always name the path involved.
#[derive(Debug)]
pub enum Error {
    /// An I/O failure on `path`.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// An invalid ignore pattern.
    Pattern(String),
    /// A malformed or unusable snapshot file.
    Snapshot { path: PathBuf, msg: String },
    /// The given path is not a directory.
    NotADir(PathBuf),
    /// The path is not valid UTF-8.
    NonUtf8(PathBuf),
    /// Invalid command-line usage.
    Usage(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {}", path.display(), source),
            Error::Pattern(p) => write!(f, "invalid pattern '{p}'"),
            Error::Snapshot { path, msg } => write!(f, "{}: {}", path.display(), msg),
            Error::NotADir(path) => write!(f, "{}: not a directory", path.display()),
            Error::NonUtf8(path) => {
                write!(f, "{}: path is not valid UTF-8", path.display())
            }
            Error::Usage(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

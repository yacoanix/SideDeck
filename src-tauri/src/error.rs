//! The single error type of the app, serializable so it can cross the Tauri IPC boundary.

use serde::{Serialize, Serializer};

/// Every fallible operation of the PC app returns this type.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// A file system or network operation failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// A JSON document could not be read or written.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// The configuration is invalid or unavailable.
    #[error("configuration error: {0}")]
    Config(String),
    /// A pairing attempt was rejected.
    #[error("pairing error: {0}")]
    Pairing(String),
    /// An input from the editor window was rejected.
    #[error("invalid input: {0}")]
    Input(String),
    /// The local server could not start.
    #[error("server error: {0}")]
    Server(String),
    /// Checking for, downloading or starting an update failed.
    #[error("update error: {0}")]
    Update(String),
}

impl AppError {
    fn kind(&self) -> &'static str {
        match self {
            Self::Io(_) => "io",
            Self::Json(_) => "json",
            Self::Config(_) => "config",
            Self::Pairing(_) => "pairing",
            Self::Input(_) => "input",
            Self::Server(_) => "server",
            Self::Update(_) => "update",
        }
    }
}

#[derive(Serialize)]
struct Wire<'a> {
    kind: &'a str,
    message: String,
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        Wire {
            kind: self.kind(),
            message: self.to_string(),
        }
        .serialize(serializer)
    }
}

/// Convenience alias used across the crate.
pub type Result<T> = std::result::Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_kind_and_message() {
        let json = serde_json::to_value(AppError::Config("bad port".into())).unwrap();
        assert_eq!(json["kind"], "config");
        assert_eq!(json["message"], "configuration error: bad port");
    }
}

use thiserror::Error;

/// Errors returned by the library and CLI.
#[derive(Debug, Error)]
pub enum SteamhurstError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, SteamhurstError>;

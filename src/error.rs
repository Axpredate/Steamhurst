use thiserror::Error;

/// Errors returned by the library and CLI.
#[derive(Debug, Error)]
pub enum SteamhurstError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Not logged in. Run `steamhurst login` first.")]
    NotLoggedIn,
    #[error("Token vault error: {0}")]
    Vault(String),
    #[error("Login error: {0}")]
    Login(String),
    #[error("Steam error: {0}")]
    Steam(String),
    #[error("Idle error: {0}")]
    Idle(String),
    #[error("Achievement error: {0}")]
    Achievement(String),
    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, SteamhurstError>;

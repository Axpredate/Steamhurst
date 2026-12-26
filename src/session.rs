//! Local account session data. Only the refresh token and an optional Steam Guard machine
//! token are secret. Neither is ever printed or written in plaintext.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Result, SteamhurstError};

pub const SESSION_VERSION: u8 = 1;

/// Tells `steamhurst` to read the session JSON from standard input instead of the vault.
/// The desktop window sets it for the idle child process, so an encrypted vault does not
/// ask for the passphrase again on a closed input.
pub const SESSION_STDIN_ENV: &str = "STEAMHURST_SESSION_STDIN";

/// Saved account session. The refresh token lets later commands sign in without a password.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Session {
    pub version: u8,
    pub account_name: String,
    pub steam_id: String,
    pub refresh_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_token: Option<String>,
    pub saved_at: u64,
}

impl Session {
    pub fn new(
        account_name: impl Into<String>,
        steam_id: impl Into<String>,
        refresh_token: String,
        machine_token: Option<String>,
    ) -> Self {
        Self {
            version: SESSION_VERSION,
            account_name: account_name.into(),
            steam_id: steam_id.into(),
            refresh_token,
            machine_token,
            saved_at: unix_time(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != SESSION_VERSION {
            return Err(SteamhurstError::Vault(format!(
                "unsupported session version {}",
                self.version
            )));
        }
        if self.refresh_token.trim().is_empty() {
            return Err(SteamhurstError::Vault(
                "session has an empty refresh token".to_string(),
            ));
        }
        Ok(())
    }
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

impl fmt::Debug for Session {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Session")
            .field("version", &self.version)
            .field("account_name", &self.account_name)
            .field("steam_id", &self.steam_id)
            .field("refresh_token", &"<redacted>")
            .field(
                "machine_token",
                &self.machine_token.as_ref().map(|_| "<redacted>"),
            )
            .field("saved_at", &self.saved_at)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_secrets() {
        let session = Session::new(
            "alice",
            "76561198000000000",
            "refresh-secret-value".to_string(),
            Some("machine-secret-value".to_string()),
        );
        let text = format!("{session:?}");
        assert!(!text.contains("refresh-secret-value"));
        assert!(!text.contains("machine-secret-value"));
        assert!(text.contains("<redacted>"));
        assert!(text.contains("alice"));
    }

    #[test]
    fn validate_rejects_empty_token_and_bad_version() {
        let mut session = Session::new("alice", "1", "token".to_string(), None);
        assert!(session.validate().is_ok());
        session.refresh_token = "  ".to_string();
        assert!(session.validate().is_err());
        session.refresh_token = "token".to_string();
        session.version = 2;
        assert!(session.validate().is_err());
    }
}

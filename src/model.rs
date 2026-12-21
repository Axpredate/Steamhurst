//! Provider-neutral data types shared by the CLI, the safety policy and the desktop UI.
//!
//! Steam is the first provider. A later provider can fill the same [`Game`] shape without
//! changing selection or UI code.

use serde::{Deserialize, Serialize};

/// Playtime below this many minutes is treated as a refund risk (Steam's 2 hour rule).
pub const REFUND_PLAYTIME_MINUTES: u32 = 120;

/// Which service a game comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    Steam,
}

impl ClientKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Steam => "steam",
        }
    }
}

/// One game with the local facts needed for safe idling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub client: ClientKind,
    pub app_id: u32,
    pub name: String,
    /// Trading cards still available from playtime, when Steam reports a count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_drops: Option<u32>,
    /// Total recorded playtime in minutes, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playtime_minutes: Option<u32>,
}

impl Game {
    pub fn steam(app_id: u32, name: impl Into<String>) -> Self {
        Self {
            client: ClientKind::Steam,
            app_id,
            name: name.into(),
            remaining_drops: None,
            playtime_minutes: None,
        }
    }

    /// True when the game is still inside Steam's normal 2 hour refund playtime limit.
    ///
    /// Steam also requires a purchase in the last 14 days. Steamhurst does not read purchase
    /// dates, so this is a playtime-only warning and the user can whitelist the game.
    pub fn refund_risk(&self) -> bool {
        self.playtime_minutes
            .is_some_and(|minutes| minutes < REFUND_PLAYTIME_MINUTES)
    }

    /// True only when Steam reported a remaining drop count of zero.
    pub fn card_drops_drained(&self) -> bool {
        self.remaining_drops == Some(0)
    }
}

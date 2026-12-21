//! Provider boundary for services beyond Steam.
//!
//! Selection, settings and UI code use [`crate::model::Game`] and never call Steam types.
//! A new service implements [`GameProvider`] and adds its backend module next to the Steam
//! one. Steam-specific network code stays in `steam.rs` and `drops.rs`.

use crate::model::{ClientKind, Game};

/// Metadata for one game service.
pub trait GameProvider: Send + Sync {
    fn client(&self) -> ClientKind;
    fn display_name(&self) -> &'static str;
    fn id_label(&self) -> &'static str;
    fn supports_card_drops(&self) -> bool;
    /// Builds a neutral game record. Steam code calls this after its own lookup.
    fn game(&self, app_id: u32, name: String) -> Game {
        Game {
            client: self.client(),
            app_id,
            name,
            remaining_drops: None,
            playtime_minutes: None,
        }
    }
}

/// Built-in Steam provider.
pub struct SteamProvider;

impl GameProvider for SteamProvider {
    fn client(&self) -> ClientKind {
        ClientKind::Steam
    }

    fn display_name(&self) -> &'static str {
        "Steam"
    }

    fn id_label(&self) -> &'static str {
        "App ID"
    }

    fn supports_card_drops(&self) -> bool {
        true
    }
}

/// All available providers. Add new entries here to extend Steamhurst beyond Steam.
pub struct ProviderRegistry {
    providers: Vec<Box<dyn GameProvider>>,
}

impl ProviderRegistry {
    pub fn with_builtin() -> Self {
        Self {
            providers: vec![Box::new(SteamProvider)],
        }
    }

    pub fn get(&self, client: ClientKind) -> Option<&dyn GameProvider> {
        self.providers
            .iter()
            .find(|provider| provider.client() == client)
            .map(|provider| provider.as_ref())
    }

    pub fn all(&self) -> impl Iterator<Item = &dyn GameProvider> {
        self.providers.iter().map(|provider| provider.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_resolves_steam_and_builds_neutral_games() {
        let registry = ProviderRegistry::with_builtin();
        let provider = registry.get(ClientKind::Steam).expect("steam provider");
        assert_eq!(provider.display_name(), "Steam");
        assert!(provider.supports_card_drops());
        let game = provider.game(440, "Team Fortress 2".to_string());
        assert_eq!(game.client, ClientKind::Steam);
        assert_eq!(game.app_id, 440);
        assert_eq!(game.name, "Team Fortress 2");
    }
}

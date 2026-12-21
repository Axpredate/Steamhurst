//! Steam Web API helpers for remaining card drops and playtime.
//!
//! Steam's `IPlayerService/GetBadges` returns a `cards_remaining` value for trading card
//! badges when a Web API key is used. `GetOwnedGames` gives total playtime, which feeds the
//! low-playtime refund guard. Both calls need a Steam Web API key. The key is read from
//! `STEAMHURST_STEAM_API_KEY` or the OS keyring and is never printed or logged.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::error::{Result, SteamhurstError};

pub const API_KEY_ENV: &str = "STEAMHURST_STEAM_API_KEY";
const KEYRING_SERVICE: &str = "Steamhurst";
const KEYRING_USER: &str = "steam-web-api-key";
const BADGES_URL: &str = "https://api.steampowered.com/IPlayerService/GetBadges/v1/";
const OWNED_GAMES_URL: &str = "https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// Where the Steam Web API key comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyStatus {
    Environment,
    Keyring,
    Missing,
}

/// Playtime and name data from `GetOwnedGames`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OwnedGameInfo {
    pub app_id: u32,
    pub name: Option<String>,
    pub playtime_minutes: Option<u32>,
}

/// Combined Web API data for one account. Any missing map or value means "unknown".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct WebData {
    /// App ID to remaining card drops. Apps without a badge entry are unknown.
    pub drops_remaining: BTreeMap<u32, u32>,
    /// App ID to total playtime in minutes.
    pub playtime_minutes: BTreeMap<u32, u32>,
    /// App ID to game name.
    pub names: BTreeMap<u32, String>,
}

fn json_u32(value: &Value) -> Option<u32> {
    if let Some(number) = value.as_u64() {
        return u32::try_from(number).ok();
    }
    value
        .as_str()
        .and_then(|text| text.trim().parse::<u32>().ok())
}

/// Parses a `GetBadges` response. Foil and special badges (`border_color` not zero) are
/// ignored. Only entries that include `cards_remaining` are returned.
pub fn parse_badges(json: &Value) -> BTreeMap<u32, u32> {
    let mut drops = BTreeMap::new();
    let Some(badges) = json
        .get("response")
        .and_then(|response| response.get("badges"))
        .and_then(Value::as_array)
    else {
        return drops;
    };
    for badge in badges {
        let Some(app_id) = badge.get("appid").and_then(json_u32) else {
            continue;
        };
        if badge.get("border_color").and_then(json_u32).unwrap_or(0) != 0 {
            continue;
        }
        if let Some(remaining) = badge.get("cards_remaining").and_then(json_u32) {
            drops.insert(app_id, remaining);
        }
    }
    drops
}

/// Parses a `GetOwnedGames` response.
pub fn parse_owned_games(json: &Value) -> Vec<OwnedGameInfo> {
    let Some(games) = json
        .get("response")
        .and_then(|response| response.get("games"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    games
        .iter()
        .filter_map(|game| {
            let app_id = game.get("appid").and_then(json_u32)?;
            Some(OwnedGameInfo {
                app_id,
                name: game
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string),
                playtime_minutes: game.get("playtime_forever").and_then(json_u32),
            })
        })
        .collect()
}

async fn get_json(url: &str, api_key: &str, params: &[(&str, &str)]) -> Result<Value> {
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(concat!("Steamhurst/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| {
            SteamhurstError::Steam(format!(
                "could not start the Steam Web API request: {}",
                error.without_url()
            ))
        })?;
    let response = client
        .get(url)
        .query(&[("key", api_key)])
        .query(params)
        .send()
        .await
        .map_err(|error| {
            SteamhurstError::Steam(format!(
                "Steam Web API request failed: {}",
                error.without_url()
            ))
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(SteamhurstError::Steam(format!(
            "Steam Web API returned HTTP {status}"
        )));
    }
    response.json::<Value>().await.map_err(|error| {
        SteamhurstError::Steam(format!(
            "Steam Web API returned unreadable JSON: {}",
            error.without_url()
        ))
    })
}

/// Reads remaining card drops for an account.
pub async fn fetch_badges(api_key: &str, steam_id: &str) -> Result<BTreeMap<u32, u32>> {
    let json = get_json(
        BADGES_URL,
        api_key,
        &[("steamid", steam_id), ("format", "json")],
    )
    .await?;
    Ok(parse_badges(&json))
}

/// Reads owned games with names and total playtime in minutes.
pub async fn fetch_owned_games(api_key: &str, steam_id: &str) -> Result<Vec<OwnedGameInfo>> {
    let json = get_json(
        OWNED_GAMES_URL,
        api_key,
        &[
            ("steamid", steam_id),
            ("include_appinfo", "1"),
            ("include_played_free_games", "1"),
            ("format", "json"),
        ],
    )
    .await?;
    Ok(parse_owned_games(&json))
}

/// Combines badges and owned-game data. A failure in one call still returns the other.
pub async fn fetch_web_data(api_key: &str, steam_id: &str) -> (WebData, Vec<String>) {
    let mut data = WebData::default();
    let mut warnings = Vec::new();
    match fetch_owned_games(api_key, steam_id).await {
        Ok(games) => {
            for game in games {
                if let Some(playtime) = game.playtime_minutes {
                    data.playtime_minutes.insert(game.app_id, playtime);
                }
                if let Some(name) = game.name {
                    data.names.insert(game.app_id, name);
                }
            }
        }
        Err(error) => warnings.push(format!("Could not read playtime: {error}")),
    }
    match fetch_badges(api_key, steam_id).await {
        Ok(drops) => data.drops_remaining = drops,
        Err(error) => warnings.push(format!("Could not read card drops: {error}")),
    }
    (data, warnings)
}

/// Live drop checker used by the idle runner at each card rotation.
#[derive(Debug, Clone)]
pub struct DropSource {
    api_key: Zeroizing<String>,
}

impl DropSource {
    pub fn new(api_key: Zeroizing<String>) -> Self {
        Self { api_key }
    }

    pub async fn fetch_badges(&self, steam_id: &str) -> Result<BTreeMap<u32, u32>> {
        fetch_badges(&self.api_key, steam_id).await
    }
}

/// Loads the Steam Web API key. Environment wins over the keyring.
pub fn load_api_key() -> Option<Zeroizing<String>> {
    if let Ok(value) = std::env::var(API_KEY_ENV) {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Some(Zeroizing::new(trimmed.to_string()));
        }
    }
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).ok()?;
    entry
        .get_password()
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(Zeroizing::new)
}

/// Reports where the key comes from without revealing it.
pub fn api_key_status() -> ApiKeyStatus {
    if std::env::var(API_KEY_ENV)
        .ok()
        .is_some_and(|value| !value.trim().is_empty())
    {
        return ApiKeyStatus::Environment;
    }
    if load_api_key().is_some() {
        ApiKeyStatus::Keyring
    } else {
        ApiKeyStatus::Missing
    }
}

/// Saves the key in the OS keyring.
pub fn save_api_key(api_key: &str) -> Result<()> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return Err(SteamhurstError::Message(
            "the Steam Web API key cannot be empty".to_string(),
        ));
    }
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|_| {
        SteamhurstError::Message(
            "the OS keyring is not available. Set STEAMHURST_STEAM_API_KEY instead.".to_string(),
        )
    })?;
    entry.set_password(trimmed).map_err(|_| {
        SteamhurstError::Message(
            "could not save the key in the OS keyring. Set STEAMHURST_STEAM_API_KEY instead."
                .to_string(),
        )
    })
}

/// Removes the key from the OS keyring. Returns true when an entry was removed.
pub fn clear_api_key() -> Result<bool> {
    let entry = match keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
        Ok(entry) => entry,
        Err(_) => return Ok(false),
    };
    match entry.delete_credential() {
        Ok(()) => Ok(true),
        Err(_) => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_badges_and_skips_foil_and_missing_counts() {
        let json: Value = serde_json::from_str(
            r#"{
                "response": {
                    "badges": [
                        {"appid": 440, "border_color": 0, "cards_remaining": 3},
                        {"appid": 570, "border_color": 0, "cards_remaining": 0},
                        {"appid": 620, "border_color": 1, "cards_remaining": 5},
                        {"appid": 730, "border_color": 0},
                        {"appid": "100", "border_color": 0, "cards_remaining": "2"},
                        {"appid": 50, "border_color": 0, "cards_remaining": 1},
                        {"border_color": 0, "cards_remaining": 4}
                    ]
                }
            }"#,
        )
        .unwrap();
        let drops = parse_badges(&json);
        assert_eq!(drops.get(&440), Some(&3));
        assert_eq!(drops.get(&570), Some(&0));
        assert_eq!(drops.get(&620), None);
        assert_eq!(drops.get(&730), None);
        assert_eq!(drops.get(&100), Some(&2));
        assert_eq!(drops.get(&50), Some(&1));
        assert_eq!(drops.len(), 4);
    }

    #[test]
    fn parses_badges_with_missing_or_bad_response() {
        assert!(parse_badges(&serde_json::json!({})).is_empty());
        assert!(parse_badges(&serde_json::json!({"response": {}})).is_empty());
        assert!(parse_badges(&serde_json::json!({"response": {"badges": "no"}})).is_empty());
    }

    #[test]
    fn parses_owned_games_with_names_and_playtime() {
        let json: Value = serde_json::from_str(
            r#"{
                "response": {
                    "game_count": 3,
                    "games": [
                        {"appid": 440, "name": "Team Fortress 2", "playtime_forever": 95},
                        {"appid": 570, "name": " Dota 2 ", "playtime_forever": 0},
                        {"appid": 620, "name": "", "playtime_forever": 400},
                        {"name": "No id"}
                    ]
                }
            }"#,
        )
        .unwrap();
        let games = parse_owned_games(&json);
        assert_eq!(games.len(), 3);
        assert_eq!(
            games[0],
            OwnedGameInfo {
                app_id: 440,
                name: Some("Team Fortress 2".to_string()),
                playtime_minutes: Some(95),
            }
        );
        assert_eq!(games[1].name.as_deref(), Some("Dota 2"));
        assert_eq!(games[2].name, None);
        assert_eq!(games[2].playtime_minutes, Some(400));
    }

    #[test]
    fn parses_empty_owned_games() {
        assert!(parse_owned_games(&serde_json::json!({"response": {}})).is_empty());
    }

    #[test]
    fn web_data_default_is_empty() {
        let data = WebData::default();
        assert!(data.drops_remaining.is_empty());
        assert!(data.playtime_minutes.is_empty());
        assert!(data.names.is_empty());
    }
}

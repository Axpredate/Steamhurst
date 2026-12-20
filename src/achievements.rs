//! Achievement schema parsing, selection, confirmation and Steam stats messages.
//!
//! The protocol structs follow Steam's client-server user-stats messages. They are kept here
//! so the rest of the crate and the tests do not depend on generated network code.

use std::collections::{BTreeMap, BTreeSet};

use prost::Message;
use serde::Serialize;
use steam_client::utils::binary_kv::{parse_binary_kv, BinaryKvValue};

/// Steam result code `OK`.
pub const ERESULT_OK: i32 = 1;
/// Achievements per store request allowed by the CLI.
pub const MAX_BATCH_SIZE: usize = 10;

/// Steam `ClientGetUserStats` request (EMsg 818).
#[derive(Clone, PartialEq, Message)]
pub struct CMsgClientGetUserStats {
    #[prost(fixed64, optional, tag = "1")]
    pub game_id: Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    pub crc_stats: Option<u32>,
    #[prost(int32, optional, tag = "3")]
    pub schema_local_version: Option<i32>,
    #[prost(fixed64, optional, tag = "4")]
    pub steam_id_for_user: Option<u64>,
}

/// Nested messages for [`CMsgClientGetUserStatsResponse`].
pub mod get_user_stats_response {
    use prost::Message;

    #[derive(Clone, PartialEq, Message)]
    pub struct Stats {
        #[prost(uint32, optional, tag = "1")]
        pub stat_id: Option<u32>,
        #[prost(uint32, optional, tag = "2")]
        pub stat_value: Option<u32>,
    }

    #[derive(Clone, PartialEq, Message)]
    pub struct AchievementBlocks {
        #[prost(uint32, optional, tag = "1")]
        pub achievement_id: Option<u32>,
        #[prost(fixed32, repeated, tag = "2")]
        pub unlock_time: Vec<u32>,
    }
}

/// Steam `ClientGetUserStatsResponse` (EMsg 819).
#[derive(Clone, PartialEq, Message)]
pub struct CMsgClientGetUserStatsResponse {
    #[prost(fixed64, optional, tag = "1")]
    pub game_id: Option<u64>,
    #[prost(int32, optional, tag = "2")]
    pub eresult: Option<i32>,
    #[prost(uint32, optional, tag = "3")]
    pub crc_stats: Option<u32>,
    #[prost(bytes = "vec", optional, tag = "4")]
    pub schema: Option<Vec<u8>>,
    #[prost(message, repeated, tag = "5")]
    pub stats: Vec<get_user_stats_response::Stats>,
    #[prost(message, repeated, tag = "6")]
    pub achievement_blocks: Vec<get_user_stats_response::AchievementBlocks>,
}

/// Nested messages for [`CMsgClientStoreUserStats2`].
pub mod store_user_stats2 {
    use prost::Message;

    #[derive(Clone, PartialEq, Message)]
    pub struct Stats {
        #[prost(uint32, optional, tag = "1")]
        pub stat_id: Option<u32>,
        #[prost(uint32, optional, tag = "2")]
        pub stat_value: Option<u32>,
    }
}

/// Steam `ClientStoreUserStats2` request (EMsg 5466).
#[derive(Clone, PartialEq, Message)]
pub struct CMsgClientStoreUserStats2 {
    #[prost(fixed64, optional, tag = "1")]
    pub game_id: Option<u64>,
    #[prost(fixed64, optional, tag = "2")]
    pub settor_steam_id: Option<u64>,
    #[prost(fixed64, optional, tag = "3")]
    pub settee_steam_id: Option<u64>,
    #[prost(uint32, optional, tag = "4")]
    pub crc_stats: Option<u32>,
    #[prost(bool, optional, tag = "5")]
    pub explicit_reset: Option<bool>,
    #[prost(message, repeated, tag = "6")]
    pub stats: Vec<store_user_stats2::Stats>,
}

/// Nested messages for [`CMsgClientStoreUserStatsResponse`].
pub mod store_user_stats_response {
    use prost::Message;

    #[derive(Clone, PartialEq, Message)]
    pub struct StatsFailedValidation {
        #[prost(uint32, optional, tag = "1")]
        pub stat_id: Option<u32>,
        #[prost(uint32, optional, tag = "2")]
        pub reverted_stat_value: Option<u32>,
    }
}

/// Steam `ClientStoreUserStatsResponse` (EMsg 821).
#[derive(Clone, PartialEq, Message)]
pub struct CMsgClientStoreUserStatsResponse {
    #[prost(fixed64, optional, tag = "1")]
    pub game_id: Option<u64>,
    #[prost(int32, optional, tag = "2")]
    pub eresult: Option<i32>,
    #[prost(uint32, optional, tag = "3")]
    pub crc_stats: Option<u32>,
    #[prost(message, repeated, tag = "4")]
    pub stats_failed_validation: Vec<store_user_stats_response::StatsFailedValidation>,
    #[prost(bool, optional, tag = "5")]
    pub stats_out_of_date: Option<bool>,
}

/// One achievement definition from the Steam schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AchievementDef {
    pub stat_id: u32,
    pub bit: u32,
    pub api_name: String,
    pub name: Option<String>,
    pub description: Option<String>,
}

/// One achievement with the account's current lock state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Achievement {
    pub stat_id: u32,
    pub bit: u32,
    pub api_name: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub achieved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlock_time: Option<u32>,
}

/// Refuses achievement changes for games on the conservative anti-cheat list.
///
/// This list is deliberately small and can grow in later releases. It is not a full database of
/// every anti-cheat game.
pub fn known_anti_cheat_name(app_id: u32) -> Option<&'static str> {
    match app_id {
        440 => Some("Team Fortress 2"),
        570 => Some("Dota 2"),
        730 => Some("Counter-Strike 2"),
        252490 => Some("Rust"),
        359550 => Some("Tom Clancy's Rainbow Six Siege"),
        553850 => Some("Helldivers 2"),
        578080 => Some("PUBG: Battlegrounds"),
        1085660 => Some("Destiny 2"),
        1172470 => Some("Apex Legends"),
        1203220 => Some("Naraka: Bladepoint"),
        1245620 => Some("Elden Ring"),
        2399830 => Some("ARK: Survival Ascended"),
        _ => None,
    }
}

/// Returns an error when the game is blocked from achievement changes by default.
pub fn ensure_unlock_allowed(app_id: u32) -> Result<(), String> {
    if let Some(name) = known_anti_cheat_name(app_id) {
        return Err(format!(
            "achievement changes are disabled for {name} (app {app_id}) because it uses anti-cheat protection"
        ));
    }
    Ok(())
}

/// Validates the batch size for store requests.
pub fn validate_batch_size(batch_size: usize) -> Result<(), String> {
    if batch_size == 0 || batch_size > MAX_BATCH_SIZE {
        return Err(format!("batch size must be between 1 and {MAX_BATCH_SIZE}"));
    }
    Ok(())
}

fn localized_string(node: &BinaryKvValue, key: &str) -> Option<String> {
    let field = node.get(key)?;
    if let Some(text) = field.as_str() {
        let trimmed = text.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    let object = field.as_object()?;
    if let Some(english) = object.get("english").and_then(BinaryKvValue::as_str) {
        let trimmed = english.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let mut keys: Vec<&String> = object.keys().collect();
    keys.sort();
    for key in keys {
        if let Some(text) = object.get(key).and_then(BinaryKvValue::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_defs(root: &BinaryKvValue) -> Vec<AchievementDef> {
    let stats = root.get("stats").or_else(|| {
        let object = root.as_object()?;
        let mut keys: Vec<&String> = object.keys().collect();
        keys.sort();
        keys.into_iter()
            .find_map(|key| object.get(key).and_then(|value| value.get("stats")))
    });
    let Some(stats) = stats.and_then(BinaryKvValue::as_object) else {
        return Vec::new();
    };

    let mut defs = Vec::new();
    for (stat_key, stat_value) in stats {
        let Ok(stat_id) = stat_key.parse::<u32>() else {
            continue;
        };
        let Some(bits) = stat_value.get("bits").and_then(BinaryKvValue::as_object) else {
            continue;
        };
        for (bit_key, bit_value) in bits {
            let Ok(bit) = bit_key.parse::<u32>() else {
                continue;
            };
            let Some(api_name) = bit_value
                .get_str("name")
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let display = bit_value.get("display");
            let name = display.and_then(|value| localized_string(value, "name"));
            let description = display.and_then(|value| localized_string(value, "desc"));
            defs.push(AchievementDef {
                stat_id,
                bit,
                api_name: api_name.to_string(),
                name,
                description,
            });
        }
    }
    defs.sort_by(|left, right| {
        left.api_name
            .to_lowercase()
            .cmp(&right.api_name.to_lowercase())
            .then(left.stat_id.cmp(&right.stat_id))
            .then(left.bit.cmp(&right.bit))
    });
    defs
}

/// Parses the binary KeyValues achievement schema sent by Steam.
pub fn parse_achievement_defs(schema: &[u8]) -> Result<Vec<AchievementDef>, String> {
    if schema.is_empty() {
        return Ok(Vec::new());
    }
    let root = parse_binary_kv(schema)
        .map_err(|error| format!("could not parse the achievement schema: {error}"))?;
    Ok(extract_defs(&root))
}

/// Joins schema definitions with unlock blocks and stat bitfields.
pub fn build_achievements(
    schema: &[u8],
    blocks: &[get_user_stats_response::AchievementBlocks],
    stats: &[(u32, u32)],
) -> Result<Vec<Achievement>, String> {
    let defs = parse_achievement_defs(schema)?;
    let mut unlock_times: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for block in blocks {
        let stat_id = block.achievement_id.unwrap_or(0);
        for (position, &time) in block.unlock_time.iter().enumerate() {
            if time != 0 {
                unlock_times.insert((stat_id, position as u32), time);
            }
        }
    }
    let mut stat_values: BTreeMap<u32, u32> = BTreeMap::new();
    for &(stat_id, value) in stats {
        let slot = stat_values.entry(stat_id).or_insert(0);
        *slot |= value;
    }
    Ok(defs
        .into_iter()
        .map(|def| {
            let unlock_time = unlock_times
                .get(&(def.stat_id, def.bit))
                .copied()
                .filter(|time| *time != 0);
            let bit_set = def.bit < 32
                && stat_values
                    .get(&def.stat_id)
                    .is_some_and(|value| (value & (1u32 << def.bit)) != 0);
            let achieved = unlock_time.is_some() || bit_set;
            Achievement {
                stat_id: def.stat_id,
                bit: def.bit,
                api_name: def.api_name,
                name: def.name,
                description: def.description,
                achieved,
                unlock_time,
            }
        })
        .collect())
}

/// Picks the requested locked achievements, keeping request order and removing duplicates.
pub fn select_locked<'a>(
    achievements: &'a [Achievement],
    requested: &[String],
) -> Result<Vec<&'a Achievement>, String> {
    let mut wanted: Vec<String> = Vec::new();
    for name in requested {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("achievement API names cannot be empty".to_string());
        }
        if !wanted.iter().any(|item| item == trimmed) {
            wanted.push(trimmed.to_string());
        }
    }
    if wanted.is_empty() {
        return Err("choose at least one achievement with --id <API_NAME>".to_string());
    }

    let mut selected = Vec::new();
    let mut unknown = Vec::new();
    let mut unlocked = Vec::new();
    for name in &wanted {
        match achievements.iter().find(|item| item.api_name == *name) {
            None => unknown.push(name.as_str()),
            Some(item) if item.achieved => unlocked.push(name.as_str()),
            Some(item) => selected.push(item),
        }
    }
    if !unknown.is_empty() {
        return Err(format!(
            "unknown achievement API name(s): {}",
            unknown.join(", ")
        ));
    }
    if !unlocked.is_empty() {
        return Err(format!(
            "already unlocked: {}. Remove these names and try again",
            unlocked.join(", ")
        ));
    }
    Ok(selected)
}

/// Exact phrase the user must type to approve an unlock preview.
pub fn confirmation_phrase(app_id: u32, selected_names: &[String]) -> String {
    format!("UNLOCK {app_id} {}", selected_names.join(","))
}

/// Checks typed confirmation input against the exact app and selected achievement list.
pub fn verify_confirmation(input: &str, app_id: u32, selected_names: &[String]) -> bool {
    input.trim() == confirmation_phrase(app_id, selected_names)
}

/// Current stat bitfields from response stats and unlock blocks.
pub fn initial_stat_values(
    stats: &[(u32, u32)],
    blocks: &[get_user_stats_response::AchievementBlocks],
) -> BTreeMap<u32, u32> {
    let mut values = BTreeMap::new();
    for &(stat_id, value) in stats {
        let slot = values.entry(stat_id).or_insert(0);
        *slot |= value;
    }
    for block in blocks {
        let stat_id = block.achievement_id.unwrap_or(0);
        let slot = values.entry(stat_id).or_insert(0);
        for (position, &time) in block.unlock_time.iter().enumerate().take(32) {
            if time != 0 {
                *slot |= 1u32 << position;
            }
        }
    }
    values
}

/// Builds one store request for a batch and updates the carried stat bitfields.
pub fn store_for_batch(
    app_id: u32,
    steam_id: u64,
    crc_stats: u32,
    stat_values: &mut BTreeMap<u32, u32>,
    batch: &[&Achievement],
) -> Result<CMsgClientStoreUserStats2, String> {
    if batch.is_empty() {
        return Err("achievement batch is empty".to_string());
    }
    let mut next_values = stat_values.clone();
    let mut changed_stats = BTreeSet::new();
    for achievement in batch {
        if achievement.bit >= 32 {
            return Err(format!(
                "achievement {} has bit {} outside the 32-bit stat group",
                achievement.api_name, achievement.bit
            ));
        }
        let slot = next_values.entry(achievement.stat_id).or_insert(0);
        *slot |= 1u32 << achievement.bit;
        changed_stats.insert(achievement.stat_id);
    }
    let stats = changed_stats
        .into_iter()
        .map(|stat_id| store_user_stats2::Stats {
            stat_id: Some(stat_id),
            stat_value: Some(next_values.get(&stat_id).copied().unwrap_or(0)),
        })
        .collect();
    *stat_values = next_values;
    Ok(CMsgClientStoreUserStats2 {
        game_id: Some(u64::from(app_id)),
        settor_steam_id: Some(steam_id),
        settee_steam_id: Some(steam_id),
        crc_stats: Some(crc_stats),
        explicit_reset: Some(false),
        stats,
    })
}

/// Checks a store response and explains any rejected stats.
pub fn check_store_response(response: &CMsgClientStoreUserStatsResponse) -> Result<(), String> {
    let result = response.eresult.unwrap_or(2);
    let mut problems = Vec::new();
    if result != ERESULT_OK {
        problems.push(format!("Steam rejected the update (result code {result})"));
    }
    if response.stats_out_of_date == Some(true) {
        problems.push("Steam says achievement stats are out of date".to_string());
    }
    if !response.stats_failed_validation.is_empty() {
        let ids: Vec<String> = response
            .stats_failed_validation
            .iter()
            .map(|item| {
                format!(
                    "stat {} became {}",
                    item.stat_id.unwrap_or(0),
                    item.reverted_stat_value.unwrap_or(0)
                )
            })
            .collect();
        problems.push(format!("stats failed validation: {}", ids.join(", ")));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// Formats a game label for previews and errors.
pub fn game_label(app_id: u32, name: Option<&str>) -> String {
    match name.map(str::trim).filter(|value| !value.is_empty()) {
        Some(name) => format!("{name} ({app_id})"),
        None => format!("App {app_id}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_nested(out: &mut Vec<u8>, key: &str, children: impl FnOnce(&mut Vec<u8>)) {
        out.push(0);
        out.extend_from_slice(key.as_bytes());
        out.push(0);
        children(out);
        out.push(8);
    }

    fn push_string(out: &mut Vec<u8>, key: &str, value: &str) {
        out.push(1);
        out.extend_from_slice(key.as_bytes());
        out.push(0);
        out.extend_from_slice(value.as_bytes());
        out.push(0);
    }

    fn schema() -> Vec<u8> {
        let mut out = Vec::new();
        push_nested(&mut out, "410110", |out| {
            push_nested(out, "stats", |out| {
                push_nested(out, "1", |out| {
                    push_string(out, "type", "4");
                    push_nested(out, "bits", |out| {
                        push_nested(out, "0", |out| {
                            push_string(out, "name", "ACH_FIRST");
                            push_nested(out, "display", |out| {
                                push_nested(out, "name", |out| {
                                    push_string(out, "english", "First!");
                                    push_string(out, "german", "Erste!");
                                });
                                push_nested(out, "desc", |out| {
                                    push_string(out, "english", "Do the first thing.");
                                });
                            });
                        });
                        push_nested(out, "1", |out| {
                            push_string(out, "name", "ACH_SECOND");
                        });
                    });
                });
                push_nested(out, "2", |out| {
                    push_string(out, "type", "4");
                    push_nested(out, "bits", |out| {
                        push_nested(out, "0", |out| {
                            push_string(out, "name", "ACH_GROUP_TWO");
                        });
                    });
                });
            });
        });
        // Root object end marker, after the nested "410110" entry.
        out.push(8);
        out
    }

    fn sample_achievements() -> Vec<Achievement> {
        let blocks = vec![get_user_stats_response::AchievementBlocks {
            achievement_id: Some(1),
            unlock_time: vec![1_700_000_000, 0],
        }];
        build_achievements(&schema(), &blocks, &[(1, 1)]).unwrap()
    }

    #[test]
    fn parses_real_shape_schema_with_display_strings() {
        let defs = parse_achievement_defs(&schema()).unwrap();
        assert_eq!(defs.len(), 3);
        let first = defs.iter().find(|def| def.api_name == "ACH_FIRST").unwrap();
        assert_eq!(first.stat_id, 1);
        assert_eq!(first.bit, 0);
        assert_eq!(first.name.as_deref(), Some("First!"));
        assert_eq!(first.description.as_deref(), Some("Do the first thing."));
        let second = defs
            .iter()
            .find(|def| def.api_name == "ACH_SECOND")
            .unwrap();
        assert_eq!(second.name, None);
        assert!(defs.iter().any(|def| def.api_name == "ACH_GROUP_TWO"));
    }

    #[test]
    fn joins_unlock_blocks_and_stat_bitfields() {
        let achievements = sample_achievements();
        let first = achievements
            .iter()
            .find(|item| item.api_name == "ACH_FIRST")
            .unwrap();
        assert!(first.achieved);
        assert_eq!(first.unlock_time, Some(1_700_000_000));
        let second = achievements
            .iter()
            .find(|item| item.api_name == "ACH_SECOND")
            .unwrap();
        assert!(!second.achieved);
        assert_eq!(second.unlock_time, None);

        let without_blocks = build_achievements(&schema(), &[], &[(1, 2)]).unwrap();
        let second = without_blocks
            .iter()
            .find(|item| item.api_name == "ACH_SECOND")
            .unwrap();
        assert!(second.achieved);
    }

    #[test]
    fn empty_or_damaged_schema_is_handled() {
        assert!(parse_achievement_defs(&[]).unwrap().is_empty());
        assert!(parse_achievement_defs(&[0xff, 0x00]).is_err());
    }

    #[test]
    fn selects_locked_achievements_and_rejects_bad_lists() {
        let achievements = sample_achievements();
        let selected = select_locked(
            &achievements,
            &[
                "ACH_SECOND".to_string(),
                "ACH_SECOND".to_string(),
                "ACH_GROUP_TWO".to_string(),
            ],
        )
        .unwrap();
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0].api_name, "ACH_SECOND");
        assert!(select_locked(&achievements, &[]).is_err());
        let unknown = select_locked(&achievements, &["NOPE".to_string()]).unwrap_err();
        assert!(unknown.contains("NOPE"));
        let unlocked = select_locked(&achievements, &["ACH_FIRST".to_string()]).unwrap_err();
        assert!(unlocked.contains("ACH_FIRST"));
    }

    #[test]
    fn confirmation_binds_app_and_exact_achievements() {
        let names = vec!["ACH_SECOND".to_string(), "ACH_GROUP_TWO".to_string()];
        let phrase = confirmation_phrase(410110, &names);
        assert_eq!(phrase, "UNLOCK 410110 ACH_SECOND,ACH_GROUP_TWO");
        assert!(verify_confirmation(
            &format!("  {phrase}  "),
            410110,
            &names
        ));
        assert!(!verify_confirmation(&phrase, 410111, &names));
        assert!(!verify_confirmation(
            &phrase,
            410110,
            &["ACH_SECOND".to_string()]
        ));
    }

    #[test]
    fn store_request_sets_bits_and_preserves_other_bits() {
        let achievements = sample_achievements();
        let selected = select_locked(
            &achievements,
            &["ACH_SECOND".to_string(), "ACH_GROUP_TWO".to_string()],
        )
        .unwrap();
        let mut values = initial_stat_values(
            &[(1, 1)],
            &[get_user_stats_response::AchievementBlocks {
                achievement_id: Some(1),
                unlock_time: vec![1_700_000_000, 0],
            }],
        );
        assert_eq!(values.get(&1), Some(&1));
        let request =
            store_for_batch(410110, 76561198000000000, 99, &mut values, &selected).unwrap();
        assert_eq!(request.game_id, Some(410110));
        assert_eq!(request.settor_steam_id, Some(76561198000000000));
        assert_eq!(request.settee_steam_id, Some(76561198000000000));
        assert_eq!(request.crc_stats, Some(99));
        assert_eq!(request.explicit_reset, Some(false));
        assert_eq!(request.stats.len(), 2);
        let stat_one = request
            .stats
            .iter()
            .find(|stat| stat.stat_id == Some(1))
            .unwrap();
        assert_eq!(stat_one.stat_value, Some(0b11));
        let stat_two = request
            .stats
            .iter()
            .find(|stat| stat.stat_id == Some(2))
            .unwrap();
        assert_eq!(stat_two.stat_value, Some(0b1));
        assert_eq!(values.get(&1), Some(&0b11));
    }

    #[test]
    fn consecutive_batches_keep_earlier_bits() {
        let achievements = sample_achievements();
        let selected = select_locked(
            &achievements,
            &["ACH_SECOND".to_string(), "ACH_GROUP_TWO".to_string()],
        )
        .unwrap();
        let mut values = initial_stat_values(&[(1, 0)], &[]);
        let first = store_for_batch(410110, 1, 0, &mut values, &selected[0..1]).unwrap();
        assert_eq!(first.stats[0].stat_value, Some(0b10));
        let second = store_for_batch(410110, 1, 0, &mut values, &selected[1..2]).unwrap();
        assert_eq!(second.stats[0].stat_id, Some(2));
        assert_eq!(second.stats[0].stat_value, Some(0b1));
        assert_eq!(values.get(&1), Some(&0b10));
    }

    #[test]
    fn rejects_bit_outside_stat_group() {
        let bad = Achievement {
            stat_id: 1,
            bit: 32,
            api_name: "BAD".to_string(),
            name: None,
            description: None,
            achieved: false,
            unlock_time: None,
        };
        let mut values = BTreeMap::new();
        let error = store_for_batch(1, 1, 0, &mut values, &[&bad]).unwrap_err();
        assert!(error.contains("BAD"));
        assert!(values.is_empty());
    }

    #[test]
    fn protocol_messages_round_trip() {
        let request = CMsgClientGetUserStats {
            game_id: Some(410110),
            crc_stats: Some(0),
            schema_local_version: None,
            steam_id_for_user: Some(76561198000000000),
        };
        let bytes = request.encode_to_vec();
        assert_eq!(CMsgClientGetUserStats::decode(&bytes[..]).unwrap(), request);

        let store = CMsgClientStoreUserStats2 {
            game_id: Some(410110),
            settor_steam_id: Some(1),
            settee_steam_id: Some(2),
            crc_stats: Some(3),
            explicit_reset: Some(false),
            stats: vec![store_user_stats2::Stats {
                stat_id: Some(1),
                stat_value: Some(0b11),
            }],
        };
        let bytes = store.encode_to_vec();
        assert_eq!(
            CMsgClientStoreUserStats2::decode(&bytes[..]).unwrap(),
            store
        );

        let response = CMsgClientGetUserStatsResponse {
            game_id: Some(410110),
            eresult: Some(1),
            crc_stats: Some(7),
            schema: Some(vec![1, 2, 3]),
            stats: vec![get_user_stats_response::Stats {
                stat_id: Some(1),
                stat_value: Some(2),
            }],
            achievement_blocks: vec![get_user_stats_response::AchievementBlocks {
                achievement_id: Some(1),
                unlock_time: vec![0, 1_700_000_000],
            }],
        };
        let bytes = response.encode_to_vec();
        assert_eq!(
            CMsgClientGetUserStatsResponse::decode(&bytes[..]).unwrap(),
            response
        );
    }

    #[test]
    fn store_response_checks_explain_failures() {
        assert!(check_store_response(&CMsgClientStoreUserStatsResponse {
            eresult: Some(1),
            ..Default::default()
        })
        .is_ok());
        let rejected = check_store_response(&CMsgClientStoreUserStatsResponse {
            eresult: Some(8),
            stats_out_of_date: Some(true),
            stats_failed_validation: vec![store_user_stats_response::StatsFailedValidation {
                stat_id: Some(4),
                reverted_stat_value: Some(0),
            }],
            ..Default::default()
        })
        .unwrap_err();
        assert!(rejected.contains("result code 8"));
        assert!(rejected.contains("out of date"));
        assert!(rejected.contains("stat 4"));
    }

    #[test]
    fn anti_cheat_games_are_blocked_by_default() {
        assert!(ensure_unlock_allowed(730).is_err());
        assert!(ensure_unlock_allowed(4000).is_ok());
        assert!(known_anti_cheat_name(1172470).is_some());
        assert!(validate_batch_size(0).is_err());
        assert!(validate_batch_size(11).is_err());
        assert!(validate_batch_size(5).is_ok());
    }
}

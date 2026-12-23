//! Pure helpers that turn Steam license and PICS data into a sorted game list.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;
use steam_client::utils::{BinaryKvValue, VdfValue};
use steam_client::{AppInfoData, LicenseEntry, PackageInfoData};

/// One game owned by the signed-in account.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LibraryGame {
    pub app_id: u32,
    pub name: String,
}

/// Package IDs from the account license list with their access tokens, sorted and unique.
///
/// Steam hides some package details unless the request carries the token from the license.
pub fn package_tokens_from_licenses(licenses: &[LicenseEntry]) -> Vec<(u32, Option<u64>)> {
    let mut tokens: BTreeMap<u32, u64> = BTreeMap::new();
    for license in licenses {
        if license.package_id != 0 {
            let token = tokens.entry(license.package_id).or_insert(0);
            if license.access_token != 0 {
                *token = license.access_token;
            }
        }
    }
    tokens
        .into_iter()
        .map(|(id, token)| (id, (token != 0).then_some(token)))
        .collect()
}

/// App IDs listed under `appids` in a PICS package description.
pub fn app_ids_from_package(package: &PackageInfoData) -> Vec<u32> {
    let mut ids = BTreeSet::new();
    if let Some(root) = &package.package_info {
        find_appids(root, &mut ids);
    }
    ids.into_iter().collect()
}

fn find_appids(value: &BinaryKvValue, ids: &mut BTreeSet<u32>) {
    let Some(object) = value.as_object() else {
        return;
    };
    for (key, child) in object {
        if key.eq_ignore_ascii_case("appids") {
            collect_u32_values(child, ids);
        } else {
            find_appids(child, ids);
        }
    }
}

fn insert_u32(value: u64, ids: &mut BTreeSet<u32>) {
    if value > 0 && value <= u32::MAX as u64 {
        ids.insert(value as u32);
    }
}

fn collect_u32_values(value: &BinaryKvValue, ids: &mut BTreeSet<u32>) {
    match value {
        BinaryKvValue::String(text) | BinaryKvValue::WideString(text) => {
            if let Ok(parsed) = text.trim().parse::<u64>() {
                insert_u32(parsed, ids);
            }
        }
        BinaryKvValue::Int32(number) => {
            if *number > 0 {
                ids.insert(*number as u32);
            }
        }
        BinaryKvValue::UInt64(number) => insert_u32(*number, ids),
        BinaryKvValue::Int64(number) => {
            if *number > 0 {
                insert_u32(*number as u64, ids);
            }
        }
        BinaryKvValue::Object(object) => {
            for child in object.values() {
                if let Some(nested) = child.as_object() {
                    if let Some(app_id) = nested.get("appid") {
                        collect_u32_values(app_id, ids);
                        continue;
                    }
                }
                collect_u32_values(child, ids);
            }
        }
        _ => {}
    }
}

/// Converts PICS app info into a game when its type is `game`.
pub fn game_from_app(app: &AppInfoData) -> Option<LibraryGame> {
    if app.app_id == 0 {
        return None;
    }
    let root = app.app_info.as_ref()?;
    let common = root.get("common");
    let app_type = common
        .and_then(|value| value.get_str("type"))
        .or_else(|| root.get_str("type"))?;
    if !app_type.trim().eq_ignore_ascii_case("game") {
        return None;
    }
    let name = common
        .and_then(|value| value.get_str("name"))
        .or_else(|| root.get_str("name"))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("App {}", app.app_id));
    Some(LibraryGame {
        app_id: app.app_id,
        name,
    })
}

/// Collapses duplicate app IDs and sorts games by name.
pub fn collect_games(apps: &HashMap<u32, AppInfoData>) -> Vec<LibraryGame> {
    let mut games: HashMap<u32, LibraryGame> = HashMap::new();
    for app in apps.values() {
        if let Some(game) = game_from_app(app) {
            games.entry(game.app_id).or_insert(game);
        }
    }
    let mut games: Vec<LibraryGame> = games.into_values().collect();
    games.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then(left.app_id.cmp(&right.app_id))
    });
    games
}

/// Parses a PICS app entry from a VDF text object. Used by tests and future cache files.
pub fn app_from_parts(app_id: u32, app_info: VdfValue) -> AppInfoData {
    AppInfoData {
        app_id,
        change_number: 0,
        missing_token: false,
        app_info: Some(app_info),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steam_client::PackageInfoData;

    fn kv_object(entries: &[(&str, BinaryKvValue)]) -> BinaryKvValue {
        let mut map = HashMap::new();
        for (key, value) in entries {
            map.insert((*key).to_string(), value.clone());
        }
        BinaryKvValue::Object(map)
    }

    fn vdf_object(entries: &[(&str, VdfValue)]) -> VdfValue {
        let mut map = HashMap::new();
        for (key, value) in entries {
            map.insert((*key).to_string(), value.clone());
        }
        VdfValue::Object(map)
    }

    fn package(package_info: BinaryKvValue) -> PackageInfoData {
        PackageInfoData {
            package_id: 1,
            change_number: 0,
            missing_token: false,
            package_info: Some(package_info),
        }
    }

    #[test]
    fn reads_app_ids_from_binary_package_variants() {
        let info = kv_object(&[(
            "appids",
            kv_object(&[
                ("0", BinaryKvValue::String("10".to_string())),
                ("1", BinaryKvValue::UInt64(440)),
                ("2", BinaryKvValue::String("not-an-id".to_string())),
                ("3", BinaryKvValue::String("10".to_string())),
            ]),
        )]);
        assert_eq!(app_ids_from_package(&package(info)), vec![10, 440]);
    }

    #[test]
    fn reads_nested_app_id_objects() {
        let info = kv_object(&[(
            "appids",
            kv_object(&[(
                "0",
                kv_object(&[("appid", BinaryKvValue::String("570".to_string()))]),
            )]),
        )]);
        assert_eq!(app_ids_from_package(&package(info)), vec![570]);
    }

    #[test]
    fn keeps_only_game_type_with_a_name() {
        let game = vdf_object(&[(
            "common",
            vdf_object(&[
                ("name", VdfValue::String("Team Fortress 2".to_string())),
                ("type", VdfValue::String("Game".to_string())),
            ]),
        )]);
        assert_eq!(
            game_from_app(&app_from_parts(440, game)),
            Some(LibraryGame {
                app_id: 440,
                name: "Team Fortress 2".to_string()
            })
        );

        let dlc = vdf_object(&[(
            "common",
            vdf_object(&[
                ("name", VdfValue::String("Some DLC".to_string())),
                ("type", VdfValue::String("DLC".to_string())),
            ]),
        )]);
        assert_eq!(game_from_app(&app_from_parts(441, dlc)), None);
    }

    #[test]
    fn sorts_and_deduplicates_games() {
        let mut apps = HashMap::new();
        apps.insert(
            570,
            app_from_parts(
                570,
                vdf_object(&[(
                    "common",
                    vdf_object(&[
                        ("name", VdfValue::String("dota 2".to_string())),
                        ("type", VdfValue::String("Game".to_string())),
                    ]),
                )]),
            ),
        );
        apps.insert(
            440,
            app_from_parts(
                440,
                vdf_object(&[(
                    "common",
                    vdf_object(&[
                        ("name", VdfValue::String("Team Fortress 2".to_string())),
                        ("type", VdfValue::String("game".to_string())),
                    ]),
                )]),
            ),
        );
        let games = collect_games(&apps);
        assert_eq!(
            games.iter().map(|g| g.app_id).collect::<Vec<_>>(),
            vec![570, 440]
        );
    }
}

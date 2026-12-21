//! User settings stored in `settings.json` in the config folder.
//!
//! Settings never contain secrets. The Steam Web API key lives in the OS keyring or the
//! `STEAMHURST_STEAM_API_KEY` environment variable.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, SteamhurstError};

const SETTINGS_FILE: &str = "settings.json";

/// Safety and idle defaults. Lists hold numeric app IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Always allowed (except for the blacklist): overrides refund and drop checks.
    pub whitelist: Vec<u32>,
    /// Never idled, even when whitelisted.
    pub blacklist: Vec<u32>,
    /// Skip games with less than 2 hours of recorded playtime (refund risk).
    pub skip_refundable: bool,
    /// In cards mode, skip games whose remaining drop count is unknown.
    pub skip_unknown_drops: bool,
    /// Base minutes per game in cards mode.
    pub rotate_minutes: u64,
    /// `cards` or `playtime`.
    pub mode: String,
    /// Optional total run time in minutes.
    pub duration_minutes: Option<u64>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            whitelist: Vec::new(),
            blacklist: Vec::new(),
            skip_refundable: true,
            skip_unknown_drops: false,
            rotate_minutes: 30,
            mode: "cards".to_string(),
            duration_minutes: None,
        }
    }
}

impl Settings {
    fn normalize(&mut self) {
        self.whitelist.retain(|id| *id != 0);
        self.whitelist.sort_unstable();
        self.whitelist.dedup();
        self.blacklist.retain(|id| *id != 0);
        self.blacklist.sort_unstable();
        self.blacklist.dedup();
        self.rotate_minutes = self.rotate_minutes.max(1);
        if self.mode != "cards" && self.mode != "playtime" {
            self.mode = "cards".to_string();
        }
        if self.duration_minutes == Some(0) {
            self.duration_minutes = None;
        }
    }
}

/// Reads and writes `settings.json`.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    config_dir: PathBuf,
}

impl SettingsStore {
    pub fn new(config_dir: impl Into<PathBuf>) -> Self {
        Self {
            config_dir: config_dir.into(),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.config_dir.join(SETTINGS_FILE)
    }

    /// Loads settings. A missing file gives defaults.
    pub fn load(&self) -> Result<Settings> {
        match fs::read(self.path()) {
            Ok(bytes) => {
                let mut settings: Settings = serde_json::from_slice(&bytes).map_err(|_| {
                    SteamhurstError::Message(format!(
                        "settings file is damaged: {}. Fix or remove it.",
                        self.path().display()
                    ))
                })?;
                settings.normalize();
                Ok(settings)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(error) => Err(error.into()),
        }
    }

    /// Saves settings with a temp file and rename.
    pub fn save(&self, settings: &Settings) -> Result<()> {
        let mut clean = settings.clone();
        clean.normalize();
        fs::create_dir_all(&self.config_dir)?;
        let bytes = serde_json::to_vec_pretty(&clean)?;
        write_atomic(&self.path(), &bytes)?;
        Ok(())
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, bytes)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "steamhurst-config-{}-{}-{tag}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn missing_file_gives_safe_defaults() {
        let dir = test_dir("defaults");
        let store = SettingsStore::new(&dir);
        let settings = store.load().unwrap();
        assert!(settings.skip_refundable);
        assert!(!settings.skip_unknown_drops);
        assert_eq!(settings.rotate_minutes, 30);
        assert_eq!(settings.mode, "cards");
        assert!(settings.whitelist.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trip_normalizes_lists_and_bad_values() {
        let dir = test_dir("roundtrip");
        let store = SettingsStore::new(&dir);
        let settings = Settings {
            whitelist: vec![570, 440, 570, 0],
            blacklist: vec![10, 10],
            skip_refundable: false,
            skip_unknown_drops: true,
            rotate_minutes: 0,
            mode: "unknown".to_string(),
            duration_minutes: Some(0),
        };
        store.save(&settings).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.whitelist, vec![440, 570]);
        assert_eq!(loaded.blacklist, vec![10]);
        assert!(!loaded.skip_refundable);
        assert!(loaded.skip_unknown_drops);
        assert_eq!(loaded.rotate_minutes, 1);
        assert_eq!(loaded.mode, "cards");
        assert_eq!(loaded.duration_minutes, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn damaged_file_reports_a_clear_error() {
        let dir = test_dir("damaged");
        fs::create_dir_all(&dir).unwrap();
        let store = SettingsStore::new(&dir);
        fs::write(store.path(), b"not json").unwrap();
        let error = store.load().unwrap_err().to_string();
        assert!(error.contains("damaged"));
        let _ = fs::remove_dir_all(&dir);
    }
}

//! Default data and configuration folders. Environment overrides keep tests and portable
//! installs away from the user's normal folders.

use std::env;
use std::path::PathBuf;

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home_dir() -> PathBuf {
    env_path("USERPROFILE")
        .or_else(|| env_path("HOME"))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn xdg_dir(variable: &str, fallback: impl FnOnce() -> PathBuf) -> PathBuf {
    env_path(variable)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(fallback)
}

/// Folder for the local database, logs and encrypted token vault.
pub fn data_dir() -> PathBuf {
    if let Some(path) = env_path("STEAMHURST_DATA_DIR") {
        return path;
    }
    if cfg!(windows) {
        env_path("LOCALAPPDATA")
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"))
            .join("Steamhurst")
    } else if cfg!(target_os = "macos") {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("Steamhurst")
    } else {
        xdg_dir("XDG_DATA_HOME", || home_dir().join(".local").join("share")).join("steamhurst")
    }
}

/// Folder for optional settings files.
pub fn config_dir() -> PathBuf {
    if let Some(path) = env_path("STEAMHURST_CONFIG_DIR") {
        return path;
    }
    if cfg!(windows) {
        env_path("APPDATA")
            .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"))
            .join("Steamhurst")
    } else if cfg!(target_os = "macos") {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("Steamhurst")
    } else {
        xdg_dir("XDG_CONFIG_HOME", || home_dir().join(".config")).join("steamhurst")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_paths_are_absolute_when_a_home_exists() {
        assert!(home_dir().is_absolute());
        assert!(data_dir().is_absolute());
        assert!(config_dir().is_absolute());
    }
}

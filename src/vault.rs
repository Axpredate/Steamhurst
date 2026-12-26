//! Local Steam login storage. Uses the OS keyring when it works, and a private file
//! readable only by the current user when the keyring is missing.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, SteamhurstError};
use crate::session::Session;

/// Old encrypted vault file. It is no longer read and is removed on the next save or logout.
const LEGACY_VAULT_FILE: &str = "vault.bin";
const SESSION_FILE: &str = "session.json";
const KEYRING_SERVICE: &str = "Steamhurst";
const KEYRING_USER: &str = "steam-session";

/// Which storage holds the current token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Keyring,
    File,
}

/// Contents of `session.json`. Keyring mode stores only the backend and account labels;
/// file mode also stores the session with the token. Both are written with user-only
/// permissions where the OS supports them.
#[derive(Debug, Serialize, Deserialize)]
struct SessionRecord {
    backend: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    steam_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<Session>,
}

/// Reads and writes the saved session in the data folder.
#[derive(Debug, Clone)]
pub struct VaultStore {
    data_dir: PathBuf,
    keyring_enabled: bool,
}

impl VaultStore {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            keyring_enabled: true,
        }
    }

    /// Turns off keyring calls. Tests use this so they never touch the real keyring.
    pub fn without_keyring(mut self) -> Self {
        self.keyring_enabled = false;
        self
    }

    /// Path of the old passphrase vault file, kept only so it can be removed.
    pub fn vault_path(&self) -> PathBuf {
        self.data_dir.join(LEGACY_VAULT_FILE)
    }

    /// Path of the saved login file.
    pub fn session_path(&self) -> PathBuf {
        self.data_dir.join(SESSION_FILE)
    }

    fn read_record(&self) -> Option<SessionRecord> {
        let bytes = fs::read(self.session_path()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn backend(&self) -> Option<Backend> {
        let record = self.read_record()?;
        match record.backend.as_str() {
            "keyring" => Some(Backend::Keyring),
            "file" if record.session.is_some() => Some(Backend::File),
            _ => None,
        }
    }

    /// Tries to save in the OS keyring. Returns `Ok(false)` when the keyring is not available.
    pub fn save_keyring(&self, session: &Session) -> Result<bool> {
        session.validate()?;
        if !self.keyring_enabled {
            return Ok(false);
        }
        let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) else {
            return Ok(false);
        };
        let json = serde_json::to_string(session)?;
        if entry.set_password(&json).is_err() {
            return Ok(false);
        }
        self.ensure_dir()?;
        let record = SessionRecord {
            backend: "keyring".to_string(),
            account_name: Some(session.account_name.clone()),
            steam_id: Some(session.steam_id.clone()),
            session: None,
        };
        write_atomic_private(&self.session_path(), &serde_json::to_vec_pretty(&record)?)?;
        let _ = fs::remove_file(self.vault_path());
        Ok(true)
    }

    /// Saves the session in a user-only file. Used when the OS keyring is not available.
    pub fn save_file(&self, session: &Session) -> Result<()> {
        session.validate()?;
        self.ensure_dir()?;
        let record = SessionRecord {
            backend: "file".to_string(),
            account_name: Some(session.account_name.clone()),
            steam_id: Some(session.steam_id.clone()),
            session: Some(session.clone()),
        };
        write_atomic_private(&self.session_path(), &serde_json::to_vec_pretty(&record)?)?;
        let _ = fs::remove_file(self.vault_path());
        if self.keyring_enabled {
            if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
                let _ = entry.delete_credential();
            }
        }
        Ok(())
    }

    /// Saves in the OS keyring when it works, otherwise in a private file.
    pub fn save_best(&self, session: &Session) -> Result<Backend> {
        if self.save_keyring(session)? {
            Ok(Backend::Keyring)
        } else {
            self.save_file(session)?;
            Ok(Backend::File)
        }
    }

    /// Loads the saved session from whichever storage holds it. `Ok(None)` means no login
    /// is saved on this computer.
    pub fn load_saved(&self) -> Result<Option<Session>> {
        match self.backend() {
            None => Ok(None),
            Some(Backend::Keyring) => self.load_keyring().map(Some),
            Some(Backend::File) => self.load_file().map(Some),
        }
    }

    pub fn load_file(&self) -> Result<Session> {
        let bytes = fs::read(self.session_path())?;
        let record: SessionRecord = serde_json::from_slice(&bytes)
            .map_err(|_| SteamhurstError::Vault("the saved login file is damaged".to_string()))?;
        let session = record.session.ok_or_else(|| {
            SteamhurstError::Vault("the saved login file has no session".to_string())
        })?;
        session.validate()?;
        Ok(session)
    }

    pub fn load_keyring(&self) -> Result<Session> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|_| {
            SteamhurstError::Vault(
                "OS keyring is not available. Run `steamhurst login` again.".to_string(),
            )
        })?;
        let json = entry.get_password().map_err(|_| {
            SteamhurstError::Vault(
                "could not read the token from the OS keyring. Run `steamhurst login` again."
                    .to_string(),
            )
        })?;
        let session: Session = serde_json::from_str(&json)
            .map_err(|_| SteamhurstError::Vault("saved keyring session is damaged".to_string()))?;
        session.validate()?;
        Ok(session)
    }

    /// Removes local session files and removes the keyring entry when that was the backend.
    pub fn clear(&self) -> Result<()> {
        let backend = self.backend();
        let session_file = self.session_path();
        if session_file.exists() {
            fs::remove_file(session_file)?;
        }
        let vault = self.vault_path();
        if vault.exists() {
            fs::remove_file(vault)?;
        }
        if self.keyring_enabled && backend == Some(Backend::Keyring) {
            if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
                let _ = entry.delete_credential();
            }
        }
        Ok(())
    }

    fn ensure_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.data_dir, fs::Permissions::from_mode(0o700));
        }
        Ok(())
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        file
    };
    #[cfg(not(unix))]
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = path.as_os_str().to_os_string();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    write_private_file(&temp, bytes)?;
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

    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "steamhurst-session-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample_session() -> Session {
        Session::new(
            "alice",
            "76561198000000000",
            "refresh-token-secret".to_string(),
            Some("machine-token-secret".to_string()),
        )
    }

    #[test]
    fn falls_back_to_a_private_session_file() {
        let dir = test_dir("roundtrip");
        let store = VaultStore::new(&dir).without_keyring();
        let session = sample_session();
        assert_eq!(store.save_best(&session).expect("save"), Backend::File);
        assert_eq!(store.backend(), Some(Backend::File));
        assert!(store.session_path().is_file());
        assert_eq!(store.load_saved().expect("load").expect("session"), session);
        store.clear().expect("clear");
        assert_eq!(store.backend(), None);
        assert!(!store.session_path().exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn removes_the_old_vault_file_on_save_and_clear() {
        let dir = test_dir("legacy");
        let store = VaultStore::new(&dir).without_keyring();
        fs::create_dir_all(&dir).expect("dir");
        fs::write(store.vault_path(), b"old encrypted vault").expect("write legacy vault");
        assert_eq!(store.backend(), None);
        store.save_file(&sample_session()).expect("save");
        assert!(!store.vault_path().exists());

        fs::write(store.vault_path(), b"old encrypted vault").expect("write legacy vault");
        store.clear().expect("clear");
        assert!(!store.vault_path().exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_a_damaged_session_file() {
        let dir = test_dir("damaged");
        let store = VaultStore::new(&dir).without_keyring();
        fs::create_dir_all(&dir).expect("dir");
        fs::write(store.session_path(), b"not json").expect("write");
        assert_eq!(store.backend(), None);
        assert!(store.load_file().is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}

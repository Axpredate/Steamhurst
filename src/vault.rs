//! Local token storage. Uses the OS keyring when it works, and an encrypted file with a
//! passphrase when the keyring is missing or when the user asks for the file vault.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use argon2::Argon2;
use chacha20poly1305::aead::{Aead, Generate, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::error::{Result, SteamhurstError};
use crate::session::Session;

const MAGIC: &[u8; 4] = b"SHV1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const VAULT_FILE: &str = "vault.bin";
const METADATA_FILE: &str = "session.json";
const KEYRING_SERVICE: &str = "Steamhurst";
const KEYRING_USER: &str = "steam-session";

/// Which storage holds the current token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Keyring,
    EncryptedFile,
}

#[derive(Debug, Serialize, Deserialize)]
struct SessionMetadata {
    backend: String,
    account_name: String,
    steam_id: String,
}

/// Encrypts plaintext with Argon2id and XChaCha20-Poly1305.
/// Output layout: `SHV1` magic, 16-byte salt, 24-byte nonce, ciphertext with tag.
pub fn encrypt_bytes(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    if passphrase.chars().count() < 8 {
        return Err(SteamhurstError::Vault(
            "passphrase must have at least 8 characters".to_string(),
        ));
    }
    let mut salt = [0u8; SALT_LEN];
    getrandom::fill(&mut salt)
        .map_err(|error| SteamhurstError::Vault(format!("random salt failed: {error}")))?;
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), &salt, &mut key)
        .map_err(|error| SteamhurstError::Vault(format!("key derivation failed: {error}")))?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key)
        .map_err(|_| SteamhurstError::Vault("key setup failed".to_string()))?;
    key.zeroize();
    let nonce = XNonce::generate();
    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .map_err(|_| SteamhurstError::Vault("encryption failed".to_string()))?;
    let mut output = Vec::with_capacity(MAGIC.len() + SALT_LEN + NONCE_LEN + ciphertext.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(&salt);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&ciphertext);
    Ok(output)
}

/// Decrypts a blob made by [`encrypt_bytes`]. A wrong passphrase and a damaged file give the
/// same error so the message does not reveal which one failed.
pub fn decrypt_bytes(blob: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    let header = MAGIC.len() + SALT_LEN + NONCE_LEN;
    if blob.len() < header + 16 || &blob[..MAGIC.len()] != MAGIC {
        return Err(SteamhurstError::Vault(
            "could not unlock vault (wrong passphrase or damaged file)".to_string(),
        ));
    }
    let salt = &blob[MAGIC.len()..MAGIC.len() + SALT_LEN];
    let nonce = XNonce::try_from(&blob[MAGIC.len() + SALT_LEN..header]).map_err(|_| {
        SteamhurstError::Vault(
            "could not unlock vault (wrong passphrase or damaged file)".to_string(),
        )
    })?;
    let ciphertext = &blob[header..];
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|error| SteamhurstError::Vault(format!("key derivation failed: {error}")))?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key)
        .map_err(|_| SteamhurstError::Vault("key setup failed".to_string()))?;
    key.zeroize();
    cipher.decrypt(&nonce, ciphertext).map_err(|_| {
        SteamhurstError::Vault(
            "could not unlock vault (wrong passphrase or damaged file)".to_string(),
        )
    })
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

    pub fn vault_path(&self) -> PathBuf {
        self.data_dir.join(VAULT_FILE)
    }

    fn metadata_path(&self) -> PathBuf {
        self.data_dir.join(METADATA_FILE)
    }

    pub fn backend(&self) -> Option<Backend> {
        if self.vault_path().is_file() {
            return Some(Backend::EncryptedFile);
        }
        let bytes = fs::read(self.metadata_path()).ok()?;
        let metadata: SessionMetadata = serde_json::from_slice(&bytes).ok()?;
        if metadata.backend == "keyring" {
            Some(Backend::Keyring)
        } else {
            None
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
        let metadata = SessionMetadata {
            backend: "keyring".to_string(),
            account_name: session.account_name.clone(),
            steam_id: session.steam_id.clone(),
        };
        write_private_file(
            &self.metadata_path(),
            &serde_json::to_vec_pretty(&metadata)?,
        )?;
        let _ = fs::remove_file(self.vault_path());
        Ok(true)
    }

    /// Encrypts the session with the passphrase and writes the vault file.
    pub fn save_encrypted(&self, session: &Session, passphrase: &str) -> Result<()> {
        session.validate()?;
        let json = serde_json::to_vec(session)?;
        let blob = encrypt_bytes(&json, passphrase)?;
        self.ensure_dir()?;
        write_atomic_private(&self.vault_path(), &blob)?;
        let _ = fs::remove_file(self.metadata_path());
        if self.keyring_enabled {
            if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
                let _ = entry.delete_credential();
            }
        }
        Ok(())
    }

    pub fn load_encrypted(&self, passphrase: &str) -> Result<Session> {
        let blob = fs::read(self.vault_path())?;
        let plaintext = decrypt_bytes(&blob, passphrase)?;
        let session: Session = serde_json::from_slice(&plaintext).map_err(|_| {
            SteamhurstError::Vault("could not read the decrypted session".to_string())
        })?;
        session.validate()?;
        Ok(session)
    }

    pub fn load_keyring(&self) -> Result<Session> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|_| {
            SteamhurstError::Vault(
                "OS keyring is not available. Run `steamhurst login --no-keyring`.".to_string(),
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
        let vault = self.vault_path();
        if vault.exists() {
            fs::remove_file(vault)?;
        }
        let metadata = self.metadata_path();
        if metadata.exists() {
            fs::remove_file(metadata)?;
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
            "steamhurst-vault-{}-{}-{tag}",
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
    fn encrypt_round_trip_and_hides_plaintext() {
        let plaintext = b"refresh-token-secret";
        let blob = encrypt_bytes(plaintext, "correct horse battery").expect("encrypt");
        assert!(!blob
            .windows(plaintext.len())
            .any(|window| window == plaintext));
        assert_eq!(
            decrypt_bytes(&blob, "correct horse battery").expect("decrypt"),
            plaintext
        );
    }

    #[test]
    fn wrong_passphrase_and_tampering_fail() {
        let blob = encrypt_bytes(b"secret", "passphrase-one").expect("encrypt");
        assert!(decrypt_bytes(&blob, "passphrase-two").is_err());
        let mut tampered = blob.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(decrypt_bytes(&tampered, "passphrase-one").is_err());
        assert!(decrypt_bytes(b"SHV1", "passphrase-one").is_err());
    }

    #[test]
    fn short_passphrase_is_rejected() {
        assert!(encrypt_bytes(b"secret", "short").is_err());
    }

    #[test]
    fn saves_and_loads_encrypted_file() {
        let dir = test_dir("roundtrip");
        let store = VaultStore::new(&dir).without_keyring();
        let session = sample_session();
        store
            .save_encrypted(&session, "strong passphrase")
            .expect("save");
        assert_eq!(store.backend(), Some(Backend::EncryptedFile));
        assert!(store.vault_path().is_file());
        let on_disk = fs::read(store.vault_path()).expect("read vault");
        assert!(!on_disk
            .windows(b"refresh-token-secret".len())
            .any(|window| window == b"refresh-token-secret"));
        let loaded = store
            .load_encrypted("strong passphrase")
            .expect("load vault");
        assert_eq!(loaded, session);
        assert!(store.load_encrypted("wrong passphrase").is_err());
        store.clear().expect("clear");
        assert_eq!(store.backend(), None);
        let _ = fs::remove_dir_all(&dir);
    }
}

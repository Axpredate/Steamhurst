//! Automatic sign-in from the Steam client installed on this PC.
//!
//! On Windows, the Steam client keeps the remembered accounts in
//! `<Steam>/config/loginusers.vdf`. The encrypted refresh tokens sit in
//! `%LOCALAPPDATA%\Steam\local.vdf` (`ConnectCache`) and are protected with Windows DPAPI for
//! the current user, with the account name as extra entropy. This module reads the account list,
//! picks the account in use (or the last used one), decrypts its token for this user only, and
//! returns a normal [`Session`]. The token is never printed or logged.
//!
//! On Linux (including DroidDeck), `local.vdf` sits in the Steam folder and each token is
//! AES-256 encrypted with the SHA-256 of the account name as the key.
//!
//! Other systems still use QR or password sign-in.

use std::fs;
use std::path::PathBuf;

#[cfg(any(windows, target_os = "linux"))]
use std::path::Path;

#[cfg(any(windows, target_os = "linux"))]
use zeroize::Zeroizing;

use crate::error::{Result, SteamhurstError};
use crate::session::Session;

const STEAM_ID64_BASE: u64 = 76_561_197_960_265_728;

#[cfg(windows)]
const STEAM_KEY: &str = r"Software\Valve\Steam";

/// One account remembered by the local Steam client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAccount {
    pub steam_id: String,
    pub account_name: String,
    pub persona_name: String,
    pub timestamp: u64,
    /// True for the account Steam is using now, or the last used one.
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VdfValue {
    Str(String),
    Block(Vec<(String, VdfValue)>),
}

struct VdfParser<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
}

impl<'a> VdfParser<'a> {
    fn next_non_space(&mut self) -> Option<char> {
        self.chars.by_ref().find(|ch| !ch.is_whitespace())
    }

    fn read_quoted(&mut self) -> String {
        let mut value = String::new();
        let mut escape = false;
        for ch in self.chars.by_ref() {
            if escape {
                match ch {
                    'n' => value.push('\n'),
                    't' => value.push('\t'),
                    other => value.push(other),
                }
                escape = false;
                continue;
            }
            match ch {
                '"' => break,
                '\\' => escape = true,
                other => value.push(other),
            }
        }
        value
    }

    fn parse_block(&mut self, top: bool) -> Option<Vec<(String, VdfValue)>> {
        let mut entries = Vec::new();
        loop {
            let Some(ch) = self.next_non_space() else {
                return if top { Some(entries) } else { None };
            };
            match ch {
                '}' => {
                    if top {
                        return None;
                    }
                    return Some(entries);
                }
                '"' => {
                    let key = self.read_quoted();
                    let next = self.next_non_space()?;
                    match next {
                        '"' => {
                            let value = self.read_quoted();
                            entries.push((key, VdfValue::Str(value)));
                        }
                        '{' => {
                            let children = self.parse_block(false)?;
                            entries.push((key, VdfValue::Block(children)));
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
    }
}

fn parse_vdf(text: &str) -> Option<Vec<(String, VdfValue)>> {
    let mut parser = VdfParser {
        chars: text.chars().peekable(),
    };
    parser.parse_block(true)
}

fn block_get<'a>(entries: &'a [(String, VdfValue)], key: &str) -> Option<&'a VdfValue> {
    entries
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value)
}

fn block_children<'a>(
    entries: &'a [(String, VdfValue)],
    key: &str,
) -> Option<&'a [(String, VdfValue)]> {
    match block_get(entries, key) {
        Some(VdfValue::Block(children)) => Some(children),
        _ => None,
    }
}

fn block_str<'a>(entries: &'a [(String, VdfValue)], key: &str) -> Option<&'a str> {
    match block_get(entries, key) {
        Some(VdfValue::Str(value)) => Some(value.as_str()),
        _ => None,
    }
}

/// Reads the accounts in a `loginusers.vdf` file.
pub fn parse_login_users(text: &str) -> Vec<LocalAccount> {
    let Some(root) = parse_vdf(text) else {
        return Vec::new();
    };
    let Some(users) = block_children(&root, "users") else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for (steam_id, value) in users {
        let VdfValue::Block(fields) = value else {
            continue;
        };
        let Some(account_name) = block_str(fields, "AccountName")
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let persona_name = block_str(fields, "PersonaName")
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(account_name);
        let timestamp = block_str(fields, "timestamp")
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(0);
        list.push(LocalAccount {
            steam_id: steam_id.clone(),
            account_name: account_name.to_string(),
            persona_name: persona_name.to_string(),
            timestamp,
            active: false,
        });
    }
    list
}

/// Reads the key and hex blob pairs in a `local.vdf` `ConnectCache` block.
pub fn parse_connect_cache(text: &str) -> Vec<(String, String)> {
    let Some(root) = parse_vdf(text) else {
        return Vec::new();
    };
    let Some(machine) = block_children(&root, "MachineUserConfigStore") else {
        return Vec::new();
    };
    let Some(software) = block_children(machine, "Software") else {
        return Vec::new();
    };
    let Some(valve) = block_children(software, "Valve") else {
        return Vec::new();
    };
    let Some(steam) = block_children(valve, "Steam") else {
        return Vec::new();
    };
    let Some(cache) = block_children(steam, "ConnectCache") else {
        return Vec::new();
    };
    cache
        .iter()
        .filter_map(|(key, value)| match value {
            VdfValue::Str(hex) if !hex.trim().is_empty() => Some((key.clone(), hex.clone())),
            _ => None,
        })
        .collect()
}

/// Decodes a hex string. Returns `None` on an odd length or a bad digit.
pub fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim();
    if !trimmed.len().is_multiple_of(2) {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let high = hex_digit(pair[0])?;
        let low = hex_digit(pair[1])?;
        out.push((high << 4) | low);
    }
    Some(out)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Standard CRC-32 (IEEE 802.3), as used in Steam's `ConnectCache` keys.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    !crc
}

/// Builds the `ConnectCache` key for an account name: lowercase hex CRC-32 plus `1`.
pub fn connect_cache_key(account_name: &str) -> String {
    format!("{:x}1", crc32(account_name.to_ascii_lowercase().as_bytes()))
}

/// The Steam install folder from the Windows registry, when it exists.
pub fn registry_steam_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        windows::registry_string(STEAM_KEY, "SteamPath")
            .filter(|path| !path.trim().is_empty())
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn steam_id_account(steam_id: &str) -> Option<u64> {
    let id: u64 = steam_id.trim().parse().ok()?;
    id.checked_sub(STEAM_ID64_BASE)
}

/// Finds the Steam folder that holds `config/loginusers.vdf`.
pub fn steam_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = registry_steam_path() {
        candidates.push(path);
    }
    candidates.extend(crate::artwork::steam_roots());
    candidates
        .into_iter()
        .find(|root| root.join("config").join("loginusers.vdf").is_file())
}

/// Lists the Steam accounts on this PC. The account in use (or last used) comes first and has
/// `active = true`.
pub fn accounts() -> Vec<LocalAccount> {
    let Some(root) = steam_root() else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(root.join("config").join("loginusers.vdf")) else {
        return Vec::new();
    };
    let mut list = parse_login_users(&text);
    if list.is_empty() {
        return list;
    }
    #[cfg(windows)]
    let active_id = windows::active_account_id();
    #[cfg(not(windows))]
    let active_id: Option<u32> = None;
    #[cfg(windows)]
    let auto_login_user = windows::registry_string(STEAM_KEY, "AutoLoginUser");
    #[cfg(not(windows))]
    let auto_login_user: Option<String> = None;

    let mut active_index = active_id.and_then(|id| {
        list.iter()
            .position(|account| steam_id_account(&account.steam_id) == Some(u64::from(id)))
    });
    if active_index.is_none() {
        if let Some(name) = auto_login_user.as_deref().map(str::trim) {
            if !name.is_empty() {
                active_index = list
                    .iter()
                    .position(|account| account.account_name.eq_ignore_ascii_case(name));
            }
        }
    }
    if active_index.is_none() {
        active_index = list
            .iter()
            .enumerate()
            .max_by_key(|(_, account)| account.timestamp)
            .map(|(index, _)| index);
    }
    if let Some(index) = active_index {
        list[index].active = true;
    }
    list.sort_by(|left, right| {
        right
            .active
            .cmp(&left.active)
            .then_with(|| right.timestamp.cmp(&left.timestamp))
            .then_with(|| left.account_name.cmp(&right.account_name))
    });
    list
}

/// True when the Steam client is running and signed in.
pub fn steam_running() -> bool {
    #[cfg(windows)]
    {
        windows::active_account_id().is_some()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Signs in with the account in use on this PC (Windows and Linux).
pub fn login() -> Result<Session> {
    let accounts = accounts();
    if accounts.is_empty() {
        return Err(SteamhurstError::Login(
            "No Steam account found on this PC. Open the Steam client, sign in with 'Remember my password', then try again."
                .to_string(),
        ));
    }
    let mut last_error = None;
    for account in &accounts {
        match login_account(account) {
            Ok(session) => return Ok(session),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        SteamhurstError::Login(
            "Could not read a saved Steam login. Use QR sign-in instead.".to_string(),
        )
    }))
}

/// Signs in as one account from the local Steam client (Windows and Linux).
pub fn login_account(account: &LocalAccount) -> Result<Session> {
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = account;
        Err(SteamhurstError::Login(
            "Sign-in from the Steam client is not available on this system. Use QR sign-in."
                .to_string(),
        ))
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
        login_account_saved(account)
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn local_vdf_path(root: Option<&Path>) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join("Steam").join("local.vdf"));
    }
    if let Some(root) = root {
        candidates.push(root.join("local.vdf"));
        candidates.push(root.join("config").join("local.vdf"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

#[cfg(any(windows, target_os = "linux"))]
fn login_account_saved(account: &LocalAccount) -> Result<Session> {
    let root = steam_root();
    let local_vdf = local_vdf_path(root.as_deref()).ok_or_else(|| {
        SteamhurstError::Login(
            "Steam's saved login file was not found. Open Steam, sign in, and turn on 'Remember my password'."
                .to_string(),
        )
    })?;
    let content = fs::read_to_string(&local_vdf).map_err(|error| {
        SteamhurstError::Login(format!("Could not read Steam's saved login: {error}"))
    })?;
    let entries = parse_connect_cache(&content);
    if entries.is_empty() {
        return Err(SteamhurstError::Login(
            "Steam has no saved login on this PC. Sign in to Steam with 'Remember my password', then try again."
                .to_string(),
        ));
    }

    let wanted = connect_cache_key(&account.account_name);
    let mut ordered: Vec<&str> = entries
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(&wanted))
        .map(|(_, blob)| blob.as_str())
        .collect();
    for (_, blob) in &entries {
        if !ordered.contains(&blob.as_str()) {
            ordered.push(blob.as_str());
        }
    }

    for hex_blob in ordered {
        let Some(blob) = decode_hex(hex_blob) else {
            continue;
        };
        let Some(plain) = unprotect_token(&blob, &account.account_name) else {
            continue;
        };
        let plain = Zeroizing::new(plain);
        let Ok(text) = std::str::from_utf8(&plain) else {
            continue;
        };
        let token = text.trim();
        if !token.starts_with("eyA") || token.len() < 100 {
            continue;
        }
        let session = Session::new(
            account.account_name.clone(),
            account.steam_id.clone(),
            token.to_string(),
            None,
        );
        session.validate()?;
        return Ok(session);
    }

    Err(SteamhurstError::Login(format!(
        "Could not read the saved Steam login for {}. Open Steam, sign in with 'Remember my password', then try again, or use QR sign-in.",
        account.account_name
    )))
}

/// Steam's Linux format: the first block is the IV (encrypted with AES-ECB), the rest is
/// AES-256-CBC with PKCS#7 padding.
#[cfg(target_os = "linux")]
fn symmetric_decrypt(blob: &[u8], key: &[u8; 32]) -> Option<Vec<u8>> {
    use aes::cipher::{block_padding::Pkcs7, BlockDecrypt, BlockDecryptMut, KeyInit, KeyIvInit};

    if blob.len() < 32 || !blob.len().is_multiple_of(16) {
        return None;
    }
    let (head, body) = blob.split_at(16);
    let mut iv = aes::Block::clone_from_slice(head);
    aes::Aes256::new(key.into()).decrypt_block(&mut iv);
    cbc::Decryptor::<aes::Aes256>::new(key.into(), &iv)
        .decrypt_padded_vec_mut::<Pkcs7>(body)
        .ok()
}

#[cfg(target_os = "linux")]
fn unprotect_token(blob: &[u8], account_name: &str) -> Option<Vec<u8>> {
    use sha2::{Digest, Sha256};

    [account_name.to_string(), account_name.to_ascii_lowercase()]
        .iter()
        .find_map(|name| symmetric_decrypt(blob, &Sha256::digest(name.as_bytes()).into()))
}

#[cfg(windows)]
fn unprotect_token(blob: &[u8], account_name: &str) -> Option<Vec<u8>> {
    if let Some(plain) = windows::dpapi_unprotect(blob, Some(account_name.as_bytes())) {
        return Some(plain);
    }
    let lower = account_name.to_ascii_lowercase();
    if lower != account_name {
        if let Some(plain) = windows::dpapi_unprotect(blob, Some(lower.as_bytes())) {
            return Some(plain);
        }
    }
    windows::dpapi_unprotect(blob, None)
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
        REG_SZ, REG_VALUE_TYPE,
    };

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn open_key(subkey: &str) -> Option<HKEY> {
        let path = wide(subkey);
        let mut key: HKEY = std::ptr::null_mut();
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) };
        if status == 0 {
            Some(key)
        } else {
            None
        }
    }

    pub fn registry_string(subkey: &str, value_name: &str) -> Option<String> {
        let key = open_key(subkey)?;
        let name = wide(value_name);
        let mut value_type: REG_VALUE_TYPE = 0;
        let mut length: u32 = 0;
        let status = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                std::ptr::null_mut(),
                &mut length,
            )
        };
        if status != 0 || length == 0 || value_type != REG_SZ {
            unsafe { RegCloseKey(key) };
            return None;
        }
        let mut buffer: Vec<u16> = vec![0; (length as usize) / 2 + 1];
        let mut actual = (buffer.len() * 2) as u32;
        let status = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                buffer.as_mut_ptr().cast::<u8>(),
                &mut actual,
            )
        };
        unsafe { RegCloseKey(key) };
        if status != 0 {
            return None;
        }
        let units = (actual as usize / 2).min(buffer.len());
        let text = &buffer[..units];
        let end = text.iter().position(|ch| *ch == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..end]))
    }

    fn registry_dword(subkey: &str, value_name: &str) -> Option<u32> {
        let key = open_key(subkey)?;
        let name = wide(value_name);
        let mut value_type: REG_VALUE_TYPE = 0;
        let mut data: u32 = 0;
        let mut length: u32 = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                (&mut data as *mut u32).cast::<u8>(),
                &mut length,
            )
        };
        unsafe { RegCloseKey(key) };
        if status == 0 && value_type == REG_DWORD {
            Some(data)
        } else {
            None
        }
    }

    pub fn active_account_id() -> Option<u32> {
        registry_dword(r"Software\Valve\Steam\ActiveProcess", "ActiveUser").filter(|id| *id != 0)
    }

    pub fn dpapi_unprotect(encrypted: &[u8], entropy: Option<&[u8]>) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: encrypted.len() as u32,
            pbData: encrypted.as_ptr() as *mut u8,
        };
        let entropy_blob = entropy.map(|bytes| CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr() as *mut u8,
        });
        let entropy_ptr = match &entropy_blob {
            Some(blob) => blob as *const CRYPT_INTEGER_BLOB,
            None => std::ptr::null(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                entropy_ptr,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
        unsafe { LocalFree(output.pbData.cast()) };
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_token_round_trip() {
        use aes::cipher::{
            block_padding::Pkcs7, BlockEncrypt, BlockEncryptMut, KeyInit, KeyIvInit,
        };
        use sha2::{Digest, Sha256};

        let key: [u8; 32] = Sha256::digest(b"someone").into();
        let iv = [7u8; 16];
        let mut head = aes::Block::clone_from_slice(&iv);
        aes::Aes256::new(&key.into()).encrypt_block(&mut head);
        let mut blob = head.to_vec();
        blob.extend(
            cbc::Encryptor::<aes::Aes256>::new(&key.into(), &iv.into())
                .encrypt_padded_vec_mut::<Pkcs7>(b"secret token"),
        );
        assert_eq!(
            super::unprotect_token(&blob, "Someone").as_deref(),
            Some(b"secret token".as_slice())
        );
    }

    use super::*;

    #[test]
    fn crc32_matches_standard_vectors_and_steam_cache_key() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
        // Real ConnectCache key from a Steam client for account name "aryan_975".
        assert_eq!(connect_cache_key("aryan_975"), "a15e32731");
        assert_eq!(connect_cache_key("TAHA_SINA"), "69f2480f1");
    }

    #[test]
    fn decodes_hex_and_rejects_bad_input() {
        assert_eq!(decode_hex("0102ff"), Some(vec![1, 2, 255]));
        assert_eq!(decode_hex("0a0B"), Some(vec![10, 11]));
        assert_eq!(decode_hex("abc"), None);
        assert_eq!(decode_hex("zz"), None);
    }

    #[test]
    fn parses_login_users() {
        let text = r#"
"users"
{
    "76561198427284817"
    {
        "AccountName"       "alice"
        "PersonaName"       "Alice"
        "RememberPassword"  "1"
        "AutoLogin"         "1"
        "timestamp"         "1797952367"
    }
    "76561199889702270"
    {
        "AccountName"       "bob"
        "PersonaName"       "Bob \"B\""
        "timestamp"         "1788452489"
    }
}
"#;
        let users = parse_login_users(text);
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].account_name, "alice");
        assert_eq!(users[0].persona_name, "Alice");
        assert_eq!(users[0].steam_id, "76561198427284817");
        assert_eq!(users[0].timestamp, 1797952367);
        assert_eq!(users[1].account_name, "bob");
        assert_eq!(users[1].persona_name, "Bob \"B\"");
    }

    #[test]
    fn parses_connect_cache_entries() {
        let text = r#"
"MachineUserConfigStore"
{
    "Software"
    {
        "Valve"
        {
            "Steam"
            {
                "ConnectCache"
                {
                    "a15e32731"     "0102ff"
                    "69f2480f1"     "aabbcc"
                }
            }
        }
    }
}
"#;
        let entries = parse_connect_cache(text);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "a15e32731");
        assert_eq!(entries[0].1, "0102ff");
        assert_eq!(entries[1].0, "69f2480f1");
    }

    #[test]
    fn rejects_bad_vdf() {
        assert!(parse_login_users("not vdf").is_empty());
        assert!(parse_connect_cache("\"MachineUserConfigStore\" {").is_empty());
    }
}

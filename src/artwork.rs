//! Extracts game art (hero wallpaper, cover and logo) from the local Steam installation.
//!
//! Steam stores library images in `appcache/librarycache` as
//! `<appid>_library_hero.jpg`, `<appid>_library_600x900.jpg` and `<appid>_logo.png`.
//! Steamhurst copies the files it finds into `data/artwork` so the UI and the
//! `artwork` command can use them without touching the Steam folder again. No network
//! download is done here; if Steam has not cached the images, the game shows a plain card.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::Result;

/// Overrides the Steam folder for portable installs and tests.
pub const STEAM_DIR_ENV: &str = "STEAMHURST_STEAM_DIR";

const HERO_NAMES: &[&str] = &[
    "_library_hero.jpg",
    "_library_hero.png",
    "_library_hero_blur.jpg",
];
const COVER_NAMES: &[&str] = &[
    "_library_600x900.jpg",
    "_library_600x900.png",
    "_header.jpg",
];
const LOGO_NAMES: &[&str] = &["_logo.png", "_logo.jpg"];

/// Paths of extracted art for one game. Missing kinds are `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Artwork {
    pub app_id: u32,
    pub hero: Option<PathBuf>,
    pub cover: Option<PathBuf>,
    pub logo: Option<PathBuf>,
    /// Steam cache folder the files came from.
    pub source: Option<PathBuf>,
}

impl Artwork {
    pub fn is_empty(&self) -> bool {
        self.hero.is_none() && self.cover.is_none() && self.logo.is_none()
    }
}

/// Copied art folder inside the Steamhurst data folder.
#[derive(Debug, Clone)]
pub struct ArtworkStore {
    data_dir: PathBuf,
    roots: Vec<PathBuf>,
}

impl ArtworkStore {
    /// Uses the detected Steam installation and `data_dir/artwork`.
    pub fn detect(data_dir: impl Into<PathBuf>) -> Self {
        Self::with_roots(steam_roots(), data_dir.into().join("artwork"))
    }

    /// Explicit roots and output folder. Tests use this with made-up folders.
    pub fn with_roots(roots: Vec<PathBuf>, art_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: art_dir.into(),
            roots,
        }
    }

    pub fn art_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Extracts art for one app ID. Returns an empty result when Steam has no cache files.
    pub fn extract(&self, app_id: u32) -> Result<Artwork> {
        let mut artwork = Artwork {
            app_id,
            ..Artwork::default()
        };
        if app_id == 0 {
            return Ok(artwork);
        }
        let mut dirs = Vec::new();
        for root in &self.roots {
            for relative in [
                ["appcache", "librarycache"],
                ["steamapps", "librarycache"],
                ["librarycache", ""],
            ] {
                let dir = relative
                    .iter()
                    .filter(|part| !part.is_empty())
                    .fold(root.clone(), |path, part| path.join(part));
                if dir.is_dir() && !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }

        for dir in &dirs {
            if artwork.hero.is_none() {
                artwork.hero = self.copy_first(dir, app_id, HERO_NAMES, "hero");
            }
            if artwork.cover.is_none() {
                artwork.cover = self.copy_first(dir, app_id, COVER_NAMES, "cover");
            }
            if artwork.logo.is_none() {
                artwork.logo = self.copy_first(dir, app_id, LOGO_NAMES, "logo");
            }
            if !artwork.is_empty() {
                artwork.source = Some(dir.clone());
            }
            if artwork.hero.is_some() && artwork.cover.is_some() && artwork.logo.is_some() {
                break;
            }
        }

        // Keep an older copy when Steam removed its cache.
        if artwork.hero.is_none() {
            artwork.hero = self.existing_copy(app_id, "hero");
        }
        if artwork.cover.is_none() {
            artwork.cover = self.existing_copy(app_id, "cover");
        }
        if artwork.logo.is_none() {
            artwork.logo = self.existing_copy(app_id, "logo");
        }
        Ok(artwork)
    }

    fn existing_copy(&self, app_id: u32, kind: &str) -> Option<PathBuf> {
        for ext in ["jpg", "png"] {
            let path = self.data_dir.join(format!("{app_id}_{kind}.{ext}"));
            if path.is_file() {
                return Some(path);
            }
        }
        None
    }

    fn copy_first(
        &self,
        dir: &Path,
        app_id: u32,
        suffixes: &[&str],
        kind: &str,
    ) -> Option<PathBuf> {
        for suffix in suffixes {
            let source = dir.join(format!("{app_id}{suffix}"));
            if !source.is_file() {
                continue;
            }
            let ext = source
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("jpg");
            let destination = self.data_dir.join(format!("{app_id}_{kind}.{ext}"));
            if fs::create_dir_all(&self.data_dir).is_err() {
                return Some(source);
            }
            if fs::copy(&source, &destination).is_ok() {
                return Some(destination);
            }
            return Some(source);
        }
        None
    }
}

/// Finds Steam roots from the override, the OS defaults and `libraryfolders.vdf`.
pub fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(path) = std::env::var_os(STEAM_DIR_ENV) {
        if !path.is_empty() {
            roots.push(PathBuf::from(path));
        }
    }
    if let Some(path) = crate::steam_local::registry_steam_path() {
        roots.push(path);
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    if let Some(home) = &home {
        #[cfg(windows)]
        {
            roots.push(home.join("Program Files (x86)").join("Steam"));
            roots.push(home.join("Program Files").join("Steam"));
            roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
            roots.push(PathBuf::from(r"C:\Steam"));
        }
        #[cfg(target_os = "macos")]
        {
            roots.push(
                home.join("Library")
                    .join("Application Support")
                    .join("Steam"),
            );
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            roots.push(home.join(".steam").join("steam"));
            roots.push(home.join(".local").join("share").join("Steam"));
            roots.push(
                home.join(".var")
                    .join("app")
                    .join("com.valvesoftware.Steam")
                    .join(".local")
                    .join("share")
                    .join("Steam"),
            );
        }
    }

    let mut expanded = Vec::new();
    for root in roots {
        if !root.is_dir() || expanded.contains(&root) {
            continue;
        }
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(text) = fs::read_to_string(&vdf) {
            for library in parse_library_folders(&text) {
                if library.is_dir() && !expanded.contains(&library) {
                    expanded.push(library);
                }
            }
        }
        expanded.push(root);
    }
    expanded
}

/// Reads `"path"` values from a Steam `libraryfolders.vdf` file.
pub fn parse_library_folders(text: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            continue;
        }
        let key = read_quoted(&mut chars);
        // Skip whitespace between the key and its value.
        let mut next = None;
        for candidate in chars.by_ref() {
            if !candidate.is_whitespace() {
                next = Some(candidate);
                break;
            }
        }
        match next {
            Some('"') => {
                let value = read_quoted(&mut chars);
                if key.eq_ignore_ascii_case("path") && !value.is_empty() {
                    let path = PathBuf::from(value);
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
            }
            Some(other) => {
                // Skip an unquoted value token.
                if other != '{' && other != '}' {
                    for candidate in chars.by_ref() {
                        if candidate == '"' || candidate == '\n' {
                            break;
                        }
                    }
                }
            }
            None => break,
        }
    }
    paths
}

fn read_quoted(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut value = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => break,
            '\\' => match chars.next() {
                Some('\\') => value.push('\\'),
                Some(other) => {
                    value.push('\\');
                    value.push(other);
                }
                None => break,
            },
            other => value.push(other),
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "steamhurst-art-{}-{}-{tag}",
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
    fn parses_library_folders_vdf() {
        let text = r#"
"libraryfolders"
{
    "0"
    {
        "path"        "C:\\Program Files (x86)\\Steam"
        "label"       ""
    }
    "1"
    {
        "path"        "/mnt/games/SteamLibrary"
        "apps" { "440" "12345" }
    }
    "contentstatsid" "123"
}
"#;
        let paths = parse_library_folders(text);
        assert_eq!(
            paths,
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from("/mnt/games/SteamLibrary")
            ]
        );
    }

    #[test]
    fn extracts_and_copies_art_from_steam_cache() {
        let root = test_dir("root");
        let cache = root.join("appcache").join("librarycache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("440_library_hero.jpg"), b"hero-bytes").unwrap();
        fs::write(cache.join("440_library_600x900.jpg"), b"cover-bytes").unwrap();
        fs::write(cache.join("440_logo.png"), b"logo-bytes").unwrap();

        let data = test_dir("data");
        let store = ArtworkStore::with_roots(vec![root.clone()], data.join("artwork"));
        let art = store.extract(440).unwrap();
        assert_eq!(art.app_id, 440);
        assert_eq!(art.source, Some(cache.clone()));
        let hero = art.hero.expect("hero");
        let cover = art.cover.expect("cover");
        let logo = art.logo.expect("logo");
        assert!(hero.starts_with(data.join("artwork")));
        assert_eq!(fs::read(&hero).unwrap(), b"hero-bytes");
        assert_eq!(fs::read(&cover).unwrap(), b"cover-bytes");
        assert_eq!(fs::read(&logo).unwrap(), b"logo-bytes");

        // A second extraction with no Steam cache still finds the earlier copy.
        let empty = test_dir("empty");
        fs::create_dir_all(&empty).unwrap();
        let again = ArtworkStore::with_roots(vec![empty.clone()], data.join("artwork"))
            .extract(440)
            .unwrap();
        assert_eq!(again.hero, Some(hero));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&data);
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn missing_art_is_empty_and_zero_app_id_is_ignored() {
        let root = test_dir("missing");
        fs::create_dir_all(root.join("appcache").join("librarycache")).unwrap();
        let store = ArtworkStore::with_roots(vec![root.clone()], root.join("out"));
        assert!(store.extract(999_999).unwrap().is_empty());
        assert!(store.extract(0).unwrap().is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}

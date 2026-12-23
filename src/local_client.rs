//! Keyless game list helper: asks the running Steam client on this PC which apps the signed-in
//! account owns. It uses the Steam client's own library (`steamclient64.dll`, Windows only), so
//! it needs no Steam Web API key and no separate sign-in.
//!
//! Candidate app IDs come from the account's cached package list (`appcache/packageinfo.vdf`),
//! so the helper works offline. The Steam client gives the answer for each candidate.

use std::collections::BTreeSet;

const PACKAGE_INFO_CACHE: &str = "packageinfo.vdf";

/// True when this build and this PC can ask the running Steam client for owned apps.
pub fn available() -> bool {
    supported() && steam_folder().is_some()
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn supported() -> bool {
    true
}

#[cfg(not(all(windows, target_pointer_width = "64")))]
fn supported() -> bool {
    false
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn steam_folder() -> Option<std::path::PathBuf> {
    let root = crate::steam_local::steam_root()?;
    root.join("steamclient64.dll").is_file().then_some(root)
}

#[cfg(not(all(windows, target_pointer_width = "64")))]
fn steam_folder() -> Option<std::path::PathBuf> {
    None
}

/// Candidate app IDs that are owned, according to the running Steam client.
///
/// This is a blocking call that must run on one thread. It returns an error text suitable for
/// the user when Steam is not running, not signed in, or the client library is missing.
pub fn owned_app_ids(candidates: &[u32]) -> std::result::Result<Vec<u32>, String> {
    #[cfg(all(windows, target_pointer_width = "64"))]
    {
        client::owned_app_ids(candidates)
    }
    #[cfg(not(all(windows, target_pointer_width = "64")))]
    {
        let _ = candidates;
        Err(
            "The local Steam client helper needs 64-bit Windows and a running Steam client."
                .to_string(),
        )
    }
}

/// Candidate app IDs from the account's cached packages (`appcache/packageinfo.vdf`).
pub fn candidate_app_ids() -> std::result::Result<Vec<u32>, String> {
    let root = steam_folder()
        .ok_or_else(|| "steamclient64.dll was not found in the Steam folder.".to_string())?;
    let path = root.join("appcache").join(PACKAGE_INFO_CACHE);
    let data = std::fs::read(&path).map_err(|_| {
        "Steam has no cached package list (appcache/packageinfo.vdf). Start Steam, sign in, then try again."
            .to_string()
    })?;
    let ids = app_ids_from_packageinfo(&data);
    if ids.is_empty() {
        return Err(
            "Steam's cached package list has no apps yet. Start Steam, sign in, then try again."
                .to_string(),
        );
    }
    Ok(ids)
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// App IDs from every `appids` object in a binary KeyValues package list.
///
/// `packageinfo.vdf` holds one binary KeyValues object per package. The `appids` object lists
/// the package's app IDs: key `"0"`, `"1"`, and so on. Values can be 32-bit integers, 64-bit
/// integers, or text numbers.
pub fn app_ids_from_packageinfo(data: &[u8]) -> Vec<u32> {
    const MARKER: &[u8] = b"\0appids\0";
    let mut ids: BTreeSet<u32> = BTreeSet::new();
    let mut pos = 0usize;
    while let Some(found) = find_bytes(&data[pos..], MARKER) {
        let mut p = pos + found + MARKER.len();
        while let Some(&kind) = data.get(p) {
            p += 1;
            if kind == 8 || kind == 11 {
                break;
            }
            let Some(end) = data[p..].iter().position(|&byte| byte == 0) else {
                break;
            };
            p += end + 1;
            match kind {
                2 => {
                    let Some(bytes) = data.get(p..p + 4) else {
                        break;
                    };
                    let value = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    if value > 0 {
                        ids.insert(value as u32);
                    }
                    p += 4;
                }
                7 => {
                    let Some(bytes) = data.get(p..p + 8) else {
                        break;
                    };
                    let mut raw = [0u8; 8];
                    raw.copy_from_slice(bytes);
                    let value = u64::from_le_bytes(raw);
                    if let Ok(app_id) = u32::try_from(value) {
                        if app_id > 0 {
                            ids.insert(app_id);
                        }
                    }
                    p += 8;
                }
                1 => {
                    let Some(end) = data[p..].iter().position(|&byte| byte == 0) else {
                        break;
                    };
                    if let Ok(text) = std::str::from_utf8(&data[p..p + end]) {
                        if let Ok(app_id) = text.trim().parse::<u32>() {
                            if app_id > 0 {
                                ids.insert(app_id);
                            }
                        }
                    }
                    p += end + 1;
                }
                _ => break,
            }
        }
        pos += found + 1;
    }
    ids.into_iter().collect()
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn steam_client_library() -> Option<std::path::PathBuf> {
    steam_folder().map(|root| root.join("steamclient64.dll"))
}

#[cfg(all(windows, target_pointer_width = "64"))]
mod client {
    use std::ffi::{c_char, c_int, c_void, CStr, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, SetDllDirectoryW, LOAD_WITH_ALTERED_SEARCH_PATH,
    };

    /// Steam's own "Steam Client" app. Every account owns it once Steam has loaded the licenses.
    const STEAM_CLIENT_APP_ID: u32 = 7;

    const INTERFACE_CLIENT: &CStr = c"SteamClient018";
    const INTERFACE_APPS: &CStr = c"STEAMAPPS_INTERFACE_VERSION008";

    type CreateInterfaceFn = unsafe extern "C" fn(*const c_char, *mut c_int) -> *mut c_void;
    type CreateSteamPipeFn = unsafe extern "C" fn(*mut c_void) -> i32;
    type ReleaseSteamPipeFn = unsafe extern "C" fn(*mut c_void, i32) -> u8;
    type ConnectToGlobalUserFn = unsafe extern "C" fn(*mut c_void, i32) -> i32;
    type ReleaseUserFn = unsafe extern "C" fn(*mut c_void, i32, i32);
    type GetISteamAppsFn =
        unsafe extern "C" fn(*mut c_void, i32, i32, *const c_char) -> *mut c_void;
    type IsSubscribedAppFn = unsafe extern "C" fn(*mut c_void, u32) -> u8;

    // ISteamClient018 vtable slots.
    const SLOT_CREATE_STEAM_PIPE: usize = 0;
    const SLOT_RELEASE_STEAM_PIPE: usize = 1;
    const SLOT_CONNECT_TO_GLOBAL_USER: usize = 2;
    const SLOT_RELEASE_USER: usize = 4;
    const SLOT_GET_ISTEAM_APPS: usize = 15;

    // ISteamApps008 vtable slot.
    const SLOT_IS_SUBSCRIBED_APP: usize = 6;

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    unsafe fn slot(object: *mut c_void, index: usize) -> *const c_void {
        let table = *(object as *const *const *const c_void);
        *table.add(index)
    }

    unsafe fn function<F: Copy>(object: *mut c_void, index: usize) -> F {
        let address = slot(object, index);
        std::mem::transmute_copy(&address)
    }

    unsafe fn export<F: Copy>(module: *mut c_void, name: &CStr) -> Option<F> {
        let address = GetProcAddress(module, name.as_ptr().cast::<u8>())?;
        let raw = address as usize as *const c_void;
        Some(std::mem::transmute_copy(&raw))
    }

    /// Releases the pipe and user when the check ends.
    struct Pipe {
        client: *mut c_void,
        pipe: i32,
        user: i32,
    }

    impl Drop for Pipe {
        fn drop(&mut self) {
            unsafe {
                if self.user != 0 {
                    let release_user: ReleaseUserFn = function(self.client, SLOT_RELEASE_USER);
                    release_user(self.client, self.pipe, self.user);
                }
                if self.pipe != 0 {
                    let release_pipe: ReleaseSteamPipeFn =
                        function(self.client, SLOT_RELEASE_STEAM_PIPE);
                    release_pipe(self.client, self.pipe);
                }
            }
        }
    }

    pub fn owned_app_ids(candidates: &[u32]) -> Result<Vec<u32>, String> {
        let library = super::steam_client_library()
            .ok_or_else(|| "steamclient64.dll was not found in the Steam folder.".to_string())?;
        let root = library
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "The Steam folder could not be read.".to_string())?;
        let search_path = format!("{};{}", root.display(), root.join("bin").display());
        let search_wide = wide(OsStr::new(&search_path));
        let library_wide = wide(library.as_os_str());
        unsafe {
            // Lets steamclient64.dll find Steam's other libraries next to it.
            SetDllDirectoryW(search_wide.as_ptr());
            let module = LoadLibraryExW(
                library_wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_WITH_ALTERED_SEARCH_PATH,
            );
            if module.is_null() {
                return Err("Could not load steamclient64.dll from the Steam folder.".to_string());
            }
            // The library stays loaded for the life of the process, as for a game.
            let create_interface: CreateInterfaceFn = export(module, c"CreateInterface")
                .ok_or_else(|| "steamclient64.dll has no CreateInterface function.".to_string())?;
            let client = create_interface(INTERFACE_CLIENT.as_ptr(), std::ptr::null_mut());
            if client.is_null() {
                return Err("Could not open the Steam client interface.".to_string());
            }
            let create_pipe: CreateSteamPipeFn = function(client, SLOT_CREATE_STEAM_PIPE);
            let pipe = create_pipe(client);
            if pipe == 0 {
                return Err(
                    "Steam is not running. Start the Steam client and sign in, then try again."
                        .to_string(),
                );
            }
            let connect: ConnectToGlobalUserFn = function(client, SLOT_CONNECT_TO_GLOBAL_USER);
            let user = connect(client, pipe);
            let pipe = Pipe { client, pipe, user };
            if pipe.user == 0 {
                return Err(
                    "Steam is not signed in. Sign in to the Steam client, then try again."
                        .to_string(),
                );
            }
            let get_apps: GetISteamAppsFn = function(client, SLOT_GET_ISTEAM_APPS);
            let apps = get_apps(client, pipe.user, pipe.pipe, INTERFACE_APPS.as_ptr());
            if apps.is_null() {
                return Err("Could not open the Steam apps interface.".to_string());
            }
            let is_subscribed: IsSubscribedAppFn = function(apps, SLOT_IS_SUBSCRIBED_APP);
            if is_subscribed(apps, STEAM_CLIENT_APP_ID) == 0 {
                return Err(
                    "Steam is still starting or signed out. Wait until Steam shows your account, then try again."
                        .to_string(),
                );
            }
            let mut owned = Vec::new();
            for &app_id in candidates {
                if is_subscribed(apps, app_id) != 0 {
                    owned.push(app_id);
                }
            }
            Ok(owned)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv_int32(app_id: i32) -> Vec<u8> {
        let mut out = vec![2];
        out.extend_from_slice(b"0\0");
        out.extend_from_slice(&app_id.to_le_bytes());
        out
    }

    #[test]
    fn reads_app_ids_from_each_appids_object() {
        let mut data = Vec::new();
        data.extend_from_slice(&[0x08, 0x08]);
        data.extend_from_slice(b"\0appids\0");
        data.extend_from_slice(&kv_int32(440));
        data.extend_from_slice(&kv_int32(570));
        data.push(8);
        data.extend_from_slice(b"\0appids\0");
        data.push(7);
        data.extend_from_slice(b"0\0");
        data.extend_from_slice(&105_600u64.to_le_bytes());
        data.push(1);
        data.extend_from_slice(b"1\0");
        data.extend_from_slice(b"413150\0");
        data.push(8);
        data.extend_from_slice(b"0appids\0");
        data.extend_from_slice(&kv_int32(999));
        assert_eq!(
            app_ids_from_packageinfo(&data),
            vec![440, 570, 105_600, 413_150]
        );
    }

    #[test]
    fn ignores_data_without_appids_objects() {
        assert!(app_ids_from_packageinfo(b"no package data here").is_empty());
        assert!(app_ids_from_packageinfo(&[]).is_empty());
    }
}

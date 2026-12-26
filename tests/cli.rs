use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_steamhurst"))
}

fn test_root(tag: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!(
        "steamhurst-test-{}-{}-{tag}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn isolated_bin(root: &std::path::Path) -> Command {
    let mut command = bin();
    command
        .env("STEAMHURST_DATA_DIR", root.join("data"))
        .env("STEAMHURST_CONFIG_DIR", root.join("config"));
    command
}

#[test]
fn prints_version() {
    let output = bin().arg("--version").output().expect("run steamhurst");
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn doctor_json_is_valid_and_uses_overridden_folders() {
    let root = test_root("doctor");
    let data = root.join("data");
    let config = root.join("config");
    let output = bin()
        .args(["doctor", "--json"])
        .env("STEAMHURST_DATA_DIR", &data)
        .env("STEAMHURST_CONFIG_DIR", &config)
        .output()
        .expect("run doctor");
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    assert_eq!(report["ok"], true);
    assert_eq!(report["version"], env!("CARGO_PKG_VERSION"));
    assert!(report["checks"]
        .as_array()
        .expect("checks array")
        .iter()
        .all(|check| check["ok"] == true));
    assert!(data.is_dir());
    assert!(config.is_dir());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn no_command_prints_help() {
    let output = bin().output().expect("run steamhurst");
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("doctor"));
    assert!(text.contains("login"));
    assert!(text.contains("library"));
    assert!(text.contains("idle"));
    assert!(text.contains("achievements"));
    assert!(text.contains("completions"));
    assert!(text.contains("Steamhurst"));
}

#[test]
fn completions_generate_for_supported_shells() {
    for shell in ["bash", "elvish", "fish", "powershell", "zsh"] {
        let output = bin()
            .args(["completions", shell])
            .output()
            .expect("run completions");
        assert!(output.status.success(), "shell {shell}");
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("steamhurst"), "shell {shell}");
    }
    let bad = bin()
        .args(["completions", "unknown-shell"])
        .output()
        .expect("run completions");
    assert!(!bad.status.success());
}

#[test]
fn status_without_session_explains_next_step() {
    let root = test_root("no-session");
    let output = isolated_bin(&root)
        .arg("status")
        .output()
        .expect("run status");
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("Not logged in"));
    assert!(text.contains("steamhurst login"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn logout_without_session_is_clean() {
    let root = test_root("logout");
    let output = isolated_bin(&root)
        .args(["logout", "--json"])
        .output()
        .expect("run logout");
    assert!(output.status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid logout JSON");
    assert_eq!(value["logged_out"], true);
    assert_eq!(value["had_session"], false);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn idle_status_and_history_are_empty_offline() {
    let root = test_root("idle-empty");
    let status = isolated_bin(&root)
        .args(["idle", "status", "--json"])
        .output()
        .expect("run idle status");
    assert!(status.status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&status.stdout).expect("valid idle status JSON");
    assert_eq!(value["running"], false);
    assert!(value["state"].is_null());

    let history = isolated_bin(&root)
        .args(["idle", "history", "--json"])
        .output()
        .expect("run idle history");
    assert!(history.status.success());
    let records: serde_json::Value =
        serde_json::from_slice(&history.stdout).expect("valid idle history JSON");
    assert_eq!(records.as_array().expect("array").len(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn idle_stop_without_session_is_clean() {
    let root = test_root("idle-stop");
    let output = isolated_bin(&root)
        .args(["idle", "stop", "--json"])
        .output()
        .expect("run idle stop");
    assert!(output.status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid idle stop JSON");
    assert_eq!(value["stop_requested"], false);
    assert_eq!(value["running"], false);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn idle_start_validates_plan_before_login() {
    let root = test_root("idle-plan");
    let output = isolated_bin(&root)
        .args(["idle", "start", "--mode", "playtime"])
        .output()
        .expect("run idle start");
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("--app") || text.contains("APP_ID"));

    let output = isolated_bin(&root)
        .args(["idle", "start", "--app", "440"])
        .output()
        .expect("run idle start");
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("Not logged in"));
    assert!(text.contains("steamhurst login"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn idle_status_reads_saved_state_and_stop_writes_flag() {
    let root = test_root("idle-state");
    let data = root.join("data");
    std::fs::create_dir_all(&data).expect("create data dir");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_secs();
    let state = serde_json::json!({
        "pid": 4242,
        "mode": "cards",
        "apps": [440, 570],
        "current_apps": [440],
        "started_at": now.saturating_sub(10),
        "updated_at": now,
        "ends_at": null,
        "status": "running"
    });
    std::fs::write(data.join("idle_state.json"), state.to_string()).expect("write state");

    let status = isolated_bin(&root)
        .args(["idle", "status", "--json"])
        .output()
        .expect("run idle status");
    assert!(status.status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&status.stdout).expect("valid status JSON");
    assert_eq!(value["running"], true);
    assert_eq!(value["state"]["pid"], 4242);

    let stop = isolated_bin(&root)
        .args(["idle", "stop", "--json"])
        .output()
        .expect("run idle stop");
    assert!(stop.status.success());
    let value: serde_json::Value = serde_json::from_slice(&stop.stdout).expect("valid stop JSON");
    assert_eq!(value["stop_requested"], true);
    assert_eq!(value["pid"], 4242);
    assert!(data.join("idle_stop.flag").is_file());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn achievements_commands_fail_cleanly_offline() {
    let root = test_root("achievements");
    let list = isolated_bin(&root)
        .args(["achievements", "list", "4000"])
        .output()
        .expect("run achievements list");
    assert!(!list.status.success());
    assert!(String::from_utf8_lossy(&list.stderr).contains("Not logged in"));

    let blocked = isolated_bin(&root)
        .args(["achievements", "unlock", "730", "--id", "ACH_TEST", "--yes"])
        .output()
        .expect("run achievements unlock");
    assert!(!blocked.status.success());
    let text = String::from_utf8_lossy(&blocked.stderr);
    assert!(text.contains("anti-cheat"));

    let bad_batch = isolated_bin(&root)
        .args([
            "achievements",
            "unlock",
            "4000",
            "--id",
            "ACH_TEST",
            "--batch-size",
            "0",
        ])
        .output()
        .expect("run achievements unlock");
    assert!(!bad_batch.status.success());
    let text = String::from_utf8_lossy(&bad_batch.stderr);
    assert!(text.contains("batch size"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn artwork_extracts_hero_from_a_local_steam_cache_fixture() {
    let root = test_root("artwork");
    let steam = root.join("steam");
    let cache = steam.join("appcache").join("librarycache");
    std::fs::create_dir_all(&cache).expect("create steam cache");
    std::fs::write(cache.join("440_library_hero.jpg"), b"fake-hero").expect("write hero");
    let output = bin()
        .args(["artwork", "440", "--json"])
        .env("STEAMHURST_DATA_DIR", root.join("data"))
        .env("STEAMHURST_CONFIG_DIR", root.join("config"))
        .env("STEAMHURST_STEAM_DIR", &steam)
        .output()
        .expect("run artwork");
    assert!(output.status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid artwork JSON");
    let hero = value["artwork"]["hero"]
        .as_str()
        .expect("hero path in JSON");
    assert!(hero.contains("artwork"), "hero path {hero}");
    assert_eq!(std::fs::read(hero).expect("copied hero"), b"fake-hero");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn artwork_without_steam_cache_is_clean() {
    let root = test_root("artwork-empty");
    let steam = root.join("steam");
    std::fs::create_dir_all(&steam).expect("create empty steam folder");
    let output = bin()
        .args(["artwork", "999999999", "--json"])
        .env("STEAMHURST_DATA_DIR", root.join("data"))
        .env("STEAMHURST_CONFIG_DIR", root.join("config"))
        .env("STEAMHURST_STEAM_DIR", &steam)
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .output()
        .expect("run artwork");
    assert!(output.status.success());
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("valid artwork JSON");
    assert!(value["artwork"]["hero"].is_null());
    assert!(value["artwork"]["cover"].is_null());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn idle_start_reads_the_session_from_stdin_when_the_window_asks() {
    let root = test_root("idle-stdin");
    let mut child = isolated_bin(&root)
        .args(["idle", "start", "--app", "440", "--explicit"])
        .env(steamhurst::session::SESSION_STDIN_ENV, "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn idle start");
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().expect("stdin pipe");
        stdin
            .write_all(
                br#"{"version":1,"account_name":"a","steam_id":"1","refresh_token":" ","saved_at":0}"#,
            )
            .expect("write session");
    }
    let output = child.wait_with_output().expect("wait idle start");
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("empty refresh token"), "stderr: {text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn idle_start_explicit_flag_is_accepted_by_the_parser() {
    let root = test_root("idle-explicit");
    let output = isolated_bin(&root)
        .args(["idle", "start", "--app", "440", "--explicit"])
        .output()
        .expect("run idle start");
    assert!(!output.status.success());
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("Not logged in"));
    let _ = std::fs::remove_dir_all(&root);
}

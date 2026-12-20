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
    assert!(text.contains("Steamhurst"));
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

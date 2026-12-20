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
    assert!(text.contains("Steamhurst"));
}

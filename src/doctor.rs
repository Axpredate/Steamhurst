//! Local environment checks. This module never contacts Steam and never reads a token vault.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::paths;
use crate::VERSION;

#[derive(Debug, Serialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct DoctorReport {
    pub version: String,
    pub target: String,
    pub data_dir: String,
    pub config_dir: String,
    pub ok: bool,
    pub checks: Vec<Check>,
}

fn check_writable_dir(name: &str, path: &Path) -> Check {
    let probe = path.join(".steamhurst-write-test");
    let result = fs::create_dir_all(path)
        .and_then(|_| fs::write(&probe, b"ok"))
        .and_then(|_| fs::remove_file(&probe));
    match result {
        Ok(()) => Check {
            name: name.to_string(),
            ok: true,
            detail: format!("{} is ready", path.display()),
        },
        Err(error) => Check {
            name: name.to_string(),
            ok: false,
            detail: format!("{} is not writable: {error}", path.display()),
        },
    }
}

/// Runs the local checks and returns a JSON-serializable report.
pub fn run() -> DoctorReport {
    let data = paths::data_dir();
    let config = paths::config_dir();
    let checks = vec![
        check_writable_dir("data directory", &data),
        check_writable_dir("config directory", &config),
    ];
    let ok = checks.iter().all(|check| check.ok);
    DoctorReport {
        version: VERSION.to_string(),
        target: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        data_dir: data.display().to_string(),
        config_dir: config.display().to_string(),
        ok,
        checks,
    }
}

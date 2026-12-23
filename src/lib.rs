//! Steamhurst: a small cross-platform Steam library idler for PC and Linux ARM64 devices.

pub mod achievements;
pub mod artwork;
pub mod config;
pub mod doctor;
pub mod drops;
pub mod error;
pub mod idle;
pub mod library;
pub mod local_client;
pub mod model;
pub mod paths;
pub mod policy;
pub mod provider;
pub mod redact;
pub mod session;
pub mod steam;
pub mod steam_local;
#[cfg(feature = "ui")]
pub mod ui;
pub mod vault;

pub use error::{Result, SteamhurstError};

/// Package version reported by the CLI and doctor command.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

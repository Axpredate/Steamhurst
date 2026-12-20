//! Steamhurst: a small cross-platform Steam library idler for PC and Linux ARM64 devices.

pub mod achievements;
pub mod doctor;
pub mod error;
pub mod idle;
pub mod library;
pub mod paths;
pub mod redact;
pub mod session;
pub mod steam;
pub mod vault;

pub use error::{Result, SteamhurstError};

/// Package version reported by the CLI and doctor command.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

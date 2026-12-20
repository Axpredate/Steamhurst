# Architecture

**Status:** P0 foundation implemented. P1 modules are planned.

## Goals

- One small Rust codebase for Windows x64, Linux x64 and Linux ARM64, including portable
  Linux runtimes and emulators.
- Low memory and fast start. No webview, browser engine or bundled .NET runtime.
- Local-first: tokens and settings stay on the user's machine.
- Safe defaults: no plaintext password storage, no telemetry, explicit approval for risky actions.

## P0 layout

```text
src/
  main.rs      CLI entry, argument parsing, doctor output
  lib.rs       library exports and version
  doctor.rs    local folder checks and JSON report
  paths.rs     OS data/config folders and environment overrides
  redact.rs    URL credential and control-character redaction
  error.rs     typed errors
tests/
  cli.rs       subprocess tests for the built binary
```

## Planned modules

| Module | Responsibility |
|---|---|
| `config` | User settings (blacklist, idling order, limits) stored locally |
| `vault` | Encrypted token storage; OS keyring adapter with passphrase file fallback |
| `steam::auth` | QR and credential login, Steam Guard challenges, refresh tokens |
| `steam::session` | Connection lifecycle, reconnect backoff, account status |
| `steam::library` | Owned games, playtime, card eligibility |
| `steam::idle` | Idle plan, play status, stop/resume, safe pacing |
| `steam::achievements` | Achievement list and approved unlock batches |
| `cli` | Human output and `--json` output for every command |

The exact protocol crate is an open decision (TD-002). The core will wrap it behind a small
internal interface so commands and tests do not depend on the library's types directly.

## Data flow

1. CLI reads settings from the config folder.
2. Vault unlocks a saved Steam refresh token, or login starts a QR/credential session.
3. Session opens a Steam connection and loads owned games.
4. Idle or achievement tasks send requests through a bounded scheduler.
5. Logs are redacted and written only to the local data folder.

## Storage

- Data folder: local database, logs, optional encrypted token vault.
- Config folder: user settings that contain no secrets.
- Environment overrides: `STEAMHURST_DATA_DIR`, `STEAMHURST_CONFIG_DIR`.
- No cloud sync and no remote server owned by the project.

## Cross-platform notes

- Core code uses only Rust standard library and cross-platform crates.
- The Linux ARM64 CLI runs in portable Linux runtimes and emulators. No Android-only code is
  needed for the CLI. The same build works on other compatible ARM64 Linux environments.
- The Android wrapper, if built later, will call the same core; it will not fork behaviour.

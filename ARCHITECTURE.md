# Architecture

**Status:** P0 and P1 are implemented. P2 and P3 modules are planned.

## Goals

- One small Rust codebase for Windows x64, Linux x64 and Linux ARM64, including portable
  Linux runtimes and emulators.
- Low memory and fast start. No webview, browser engine or bundled .NET runtime.
- Local-first: tokens and settings stay on the user's machine.
- Safe defaults: no plaintext password storage, no telemetry, explicit approval for risky actions.

## Implemented layout

```text
src/
  main.rs      CLI entry, argument parsing, output, interactive prompts
  lib.rs       library exports and version
  doctor.rs    local folder checks and JSON report
  paths.rs     OS data/config folders and environment overrides
  redact.rs    URL credential and control-character redaction
  error.rs     typed errors
  session.rs   saved account session data; Debug redacts secrets
  vault.rs     Argon2id + XChaCha20-Poly1305 file vault and OS keyring adapter
  steam.rs     Steam login flow, live session check, PICS library loading
  library.rs   pure license/package/app parsing and sorting helpers
tests/
  cli.rs       subprocess tests for the built binary
```

## Planned modules

| Module | Responsibility |
|---|---|
| `config` | User settings (blacklist, idling order, limits) stored locally |
| `steam::idle` | Idle plan, play status, stop/resume, safe pacing |
| `steam::achievements` | Achievement list and approved unlock batches |

## Dependencies

- `steam-auth-rs` handles QR login, password login, Steam Guard and refresh tokens.
- `steam-client-rs` handles the Steam CM connection, licenses and PICS product info.
- Both are MIT-licensed. They sit behind `steam.rs`; commands and parsing helpers do not
  depend on their network types.
- `argon2`, `chacha20poly1305`, `getrandom` and `zeroize` protect the local token vault.
- `keyring` uses the OS keyring when it is available.
- `qrcode` renders the Steam QR login link in the terminal.

## Data flow

1. CLI reads settings from the config folder.
2. `login` starts a QR or password session with Steam. Steam Guard is handled in the terminal.
3. The refresh token is saved in the OS keyring or in an encrypted vault file.
4. `status` reads the saved token, logs on to Steam and confirms the account.
5. `library` logs on, waits for the license list, requests PICS package info to find app IDs,
   requests PICS app info for names, keeps `game` entries and sorts them.
6. All errors pass through redaction before they reach the terminal.

## Storage

- Data folder: local `vault.bin` or `session.json`, logs, and future local database.
- Config folder: user settings that contain no secrets.
- Environment overrides: `STEAMHURST_DATA_DIR`, `STEAMHURST_CONFIG_DIR`.
- No cloud sync and no remote server owned by the project.

## Cross-platform notes

- Core code uses Rust and cross-platform crates only.
- The Linux ARM64 CLI runs in portable Linux runtimes and emulators. No Android-only code is
  needed for the CLI. The same build works on other compatible ARM64 Linux environments.
- The Android wrapper, if built later, will call the same core; it will not fork behaviour.

# Architecture

**Status:** P0, P1, P2, P3 and P4 packaging are implemented. Live account checks and the first
tagged release are pending.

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
  steam.rs     Steam login, session check, PICS library, idle runner, achievement requests
  library.rs   pure license/package/app parsing and sorting helpers
  idle.rs      pure idle scheduler, pacing, backoff, run state and history files
  achievements.rs  schema parsing, lock selection, confirmation, user-stats protobuf messages
tests/
  cli.rs       subprocess tests for the built binary
```

## Implemented features

| Module | Responsibility |
|---|---|
| `idle` | Validated idle plan, deterministic schedule with seed, random card rotation gaps, heartbeats, reconnect backoff, state/stop/history files |
| `achievements` | Binary KV schema parser, lock join, exact confirmation phrase, stat bitfields, user-stats message structs, response checks, anti-cheat block list |
| `steam` live layer | `games_played` runner loop, Ctrl+C and stop flag handling, reconnect loop, user-stats and store requests, clean logoff |

A future `config` module can store user defaults. It is not required for the current commands.

## Dependencies

- `steam-auth-rs` handles QR login, password login, Steam Guard and refresh tokens.
- `steam-client-rs` handles the Steam CM connection, licenses, PICS product info and
  `games_played`. Both are MIT-licensed. They sit behind `steam.rs`; commands and parsing
  helpers do not depend on their network types.
- `prost` encodes the user-stats message structs in `achievements.rs` through the public
  generic request methods in `steam-client-rs`. `steam-enums` supplies message IDs.
- `clap_complete` generates shell completions from the same clap command definition.

## Release workflow

`.github/workflows/release.yml` runs on `v*` tags and on manual dispatch. It cross-builds
Linux x64, Linux ARM64 and Windows x64 (MinGW), smoke-tests `doctor --json` on Linux x64 and
Linux ARM64 (QEMU), and packages archives with `SHA256SUMS`. Only a `v*` tag run publishes a
GitHub release with the workflow token. A manual run uploads build artifacts only.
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
6. `idle start` logs on, sends the playing status, polls every second for stop flags, rotation,
   heartbeat, Ctrl+C and connection events, reconnects with backoff, then clears the playing
   status and logs off.
7. `achievements list` sends `ClientGetUserStats`, parses the schema and lock state and closes
   the session. `achievements unlock` shows the preview, asks for the exact phrase, logs on
   again, re-checks the lock state and sends `ClientStoreUserStats2` in batches.
8. `completions <shell>` prints a completion script from the clap definition without network
   access.
9. All errors pass through redaction before they reach the terminal.

## Storage

- Data folder: local `vault.bin` or `session.json`, `idle_state.json`, `idle_stop.flag` and
  `idle_history.jsonl`. Idle files contain no tokens.
- Config folder: user settings that contain no secrets.
- Environment overrides: `STEAMHURST_DATA_DIR`, `STEAMHURST_CONFIG_DIR`.
- No cloud sync and no remote server owned by the project.

## Cross-platform notes

- Core code uses Rust and cross-platform crates only.
- The Linux ARM64 CLI runs in portable Linux runtimes and emulators. No Android-only code is
  needed for the CLI. The same build works on other compatible ARM64 Linux environments.
- The Android wrapper, if built later, will call the same core; it will not fork behaviour.

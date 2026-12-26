# Architecture

**Status:** P0, P1, P2, P3, P4 packaging and the P6 desktop UI and safety fail-safes are
implemented. Live account checks and the first tagged release are pending.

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
  vault.rs     OS keyring adapter and user-only session file fallback
  model.rs     provider-neutral Game and ClientKind types
  provider.rs  GameProvider trait and ProviderRegistry (Steam is the first provider)
  policy.rs    pure fail-safe selection: blacklist, whitelist, refund guard, drop checks
  config.rs    settings.json in the config folder (lists and idle defaults, no secrets)
  drops.rs     Steam Web API: remaining card drops, playtime, API key storage and parsing
  artwork.rs   finds the Steam folder and copies cached hero, cover and logo art locally
  ui.rs        optional egui desktop app (feature `ui`, enabled by default)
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
| `model` + `provider` | Neutral `Game` shape and provider boundary. Steam code fills the neutral shape; policy and UI never call Steam network types. |
| `policy` | Applies fail-safes in order: blacklist, whitelist force-keep, low-playtime refund guard, zero-drop skip, optional unknown-drop skip. Pure and tested. |
| `config` | Loads and saves `settings.json` with whitelist, blacklist, `skip_refundable`, `skip_unknown_drops`, mode, rotation and duration. No secrets. |
| `drops` | Steam Web API `GetBadges` (`cards_remaining`) and `GetOwnedGames` (playtime and names), API key from env or OS keyring, live drop checker for card rotations. |
| `artwork` | Parses `libraryfolders.vdf`, finds `appcache/librarycache`, copies hero/cover/logo to `data/artwork`. No network. |
| `idle` | Validated idle plan, deterministic schedule with seed, random card rotation gaps, heartbeats, reconnect backoff, state/stop/history files, live app-list replacement |
| `achievements` | Binary KV schema parser, lock join, exact confirmation phrase, stat bitfields, user-stats message structs, response checks, anti-cheat block list |
| `ui` | Optional egui desktop window: library grid, Steam art wallpaper, drop/playtime badges, fail-safe panel, settings, start/stop through the normal CLI child process |
| `steam` live layer | `games_played` runner loop, drop refresh at rotations, Ctrl+C and stop flag handling, reconnect loop, user-stats and store requests, clean logoff |

## Dependencies

- `steam-auth-rs` handles QR login, password login, Steam Guard and refresh tokens.
- `steam-client-rs` handles the Steam CM connection, licenses, PICS product info and
  `games_played`. Both are MIT-licensed. They sit behind `steam.rs`; commands and parsing
  helpers do not depend on their network types.
- `prost` encodes the user-stats message structs in `achievements.rs` through the public
  generic request methods in `steam-client-rs`. `steam-enums` supplies message IDs.
- `clap_complete` generates shell completions from the same clap command definition.
- `reqwest` (rustls) calls the Steam Web API for card drops and playtime. Errors strip the URL
  so the API key never appears in a message.
- `eframe`/`egui` 0.29 and `image` 0.25 provide the optional native desktop UI. No webview,
  Node, Tauri or .NET runtime is bundled. Without default features the crate builds CLI-only.
- The desktop app runs network work on helper threads with a local Tokio runtime and launches
  idling as a child `steamhurst idle start --explicit` process, so idle state stays in one place.

## Release workflow

`.github/workflows/release.yml` runs on `v*` tags and on manual dispatch. It cross-builds
Linux x64, Linux ARM64 and Windows x64 (MinGW), smoke-tests `doctor --json` on Linux x64 and
Linux ARM64 (QEMU), and packages archives with `SHA256SUMS`. Only a `v*` tag run publishes a
GitHub release with the workflow token. A manual run uploads build artifacts only.
- `getrandom` and `zeroize` support random idle gaps and secret cleanup in memory.
- `keyring` stores the Steam login and the API key in the OS keyring when it is available.
- `qrcode` renders the Steam QR login link in the terminal.

## Data flow

1. CLI reads settings from the config folder.
2. `login` starts a QR or password session with Steam. Steam Guard is handled in the terminal.
3. The refresh token is saved in the OS keyring, or in `session.json` with user-only permissions
   when the keyring is missing.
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
9. `drops` or the UI loads the API key from the environment or keyring, calls
   `IPlayerService/GetBadges` and `GetOwnedGames`, and fills the neutral `Game` drop and
   playtime fields. `api-key set` stores the key in the OS keyring.
10. `idle start` builds `Game` records for the requested apps, runs `policy::select_apps`,
    prints skipped games, then starts the runner. In cards mode a live drop check at each
    rotation removes drained apps, records history and ends with reason `no-card-drops` when no
    app remains. `--explicit` skips the filter.
11. `artwork` and the UI find the local Steam folder and library folders, parse
    `libraryfolders.vdf`, and copy cached images into the data folder.
12. All errors pass through redaction before they reach the terminal.

## Adding another provider

1. Add a variant to `model::ClientKind`.
2. Implement `provider::GameProvider` and register it in `ProviderRegistry::with_builtin`.
3. Put network calls in a backend module next to `steam.rs`; return neutral `Game` records
   with optional drop count and playtime.
4. Add provider-specific artwork lookup next to `artwork.rs`.
5. Policy, settings, CLI selection and UI need no provider-specific code.

## Storage

- Data folder: local `session.json`, `idle_state.json`, `idle_stop.flag`, `idle_history.jsonl`
  and `artwork/` copies of Steam cache images. Idle files contain no tokens. With a keyring,
  `session.json` holds labels only; without one, it also holds the session.
- Config folder: `settings.json` with app lists and idle defaults; it contains no secrets. The
  Steam Web API key lives in the OS keyring or `STEAMHURST_STEAM_API_KEY`.
- Environment overrides: `STEAMHURST_DATA_DIR`, `STEAMHURST_CONFIG_DIR`.
- No cloud sync and no remote server owned by the project.

## Cross-platform notes

- Core code uses Rust and cross-platform crates only.
- The Linux ARM64 CLI runs in portable Linux runtimes and emulators. No Android-only code is
  needed. The same build works on other compatible ARM64 Linux environments.
- There is no Android APK wrapper. Steamhurst targets desktop and portable Linux ARM64 only.

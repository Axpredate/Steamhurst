# Changelog

All notable changes to Steamhurst are recorded here.

## [Unreleased]

### Added - v0.1.1 ARM64 AppImage

- `steamhurst-linux-arm64.AppImage` in the release workflow, built with appimagetool and the
  type2 ARM64 runtime. It starts the desktop app with no arguments, or the CLI with arguments.
  Added desktop entry, AppRun and icon under `packaging/`. Smoke test unpacks the AppImage and
  runs `doctor --json` under QEMU. Published release v0.1.0 is in the repository history.

### Added - P6 card drop counts, safety fail-safes and desktop UI

- Remaining card drops per game through the Steam Web API (`GetBadges`, `cards_remaining`) and
  total playtime through `GetOwnedGames`. New `drops`, `api-key set|status|clear` commands. The
  key is stored in the OS keyring or `STEAMHURST_STEAM_API_KEY` and never printed.
- Safety fail-safes in `settings.json`: blacklist, whitelist, low-playtime refund guard (under
  2 hours, default on) and optional strict unknown-drop skip. `idle start` prints skipped games
  and reasons; `--explicit` skips the filter. Card mode re-checks drops at rotations, removes
  drained games and ends with `no-card-drops` when none remain. `idle state` saves last known
  drop counts.
- Desktop UI (`steamhurst gui`, alias `ui`) with egui: game card grid, Steam hero wallpaper,
  drop/playtime/refund badges, search and filters, farm plan panel, live idle status, and a
  settings window for the API key and app lists. Optional feature `ui` (default on).
- Steam artwork extraction (`artwork.rs`, `artwork <APP_ID>`): finds Steam folders and
  `libraryfolders.vdf`, copies cached hero, cover and logo art into `data/artwork` without
  network downloads.
- Provider boundary: neutral `model::Game`, `provider::GameProvider` and `ProviderRegistry`,
  so another store can be added without changing policy or UI.
- Offline tests for drop JSON parsing, policy rules, settings, artwork extraction, provider
  registry, UI helpers and CLI artwork paths. Total 67 tests.

### Added - P4 release packaging and shell completions

- `.github/workflows/release.yml` for `v*` tags: Linux x64, Linux ARM64 and Windows x64
  packages, `SHA256SUMS`, `doctor --json` smoke tests for Linux x64 and Linux ARM64 (QEMU), and
  a GitHub release. Windows x64 smoke tests run in CI. Release v0.1.0 is published.
- `steamhurst completions <bash|elvish|fish|powershell|zsh>`.
- README install steps, checksum checks and Linux ARM64 portable notes.

### Added - P2 card farming and playtime idling

- `steamhurst idle start`, `idle status`, `idle stop` and `idle history` commands with JSON
  output. Card mode rotates one game at a time with paced random gaps; playtime mode idles up
  to 32 games together.
- Playing heartbeats every 15 to 30 minutes, reconnect backoff from 5 to 300 seconds, clean stop
  on duration end, stop flag, Ctrl+C and unrecoverable errors, plus local state and history.
- Card drop counts are not queried from Steam yet; card mode uses time-based rotation.

### Added - P3 achievements with explicit approval

- `steamhurst achievements list <APP_ID> [--json]` and
  `steamhurst achievements unlock <APP_ID> --id NAME [--id NAME]` with preview, exact typed
  confirmation phrase, `--yes` script path and bounded batches (1 to 10, default 5).
- Achievement schema parsing, lock-state join, stat bitfield updates and response error reports
  naming the game and failed batch achievements.
- Conservative default anti-cheat block list for achievement changes.
- `prost` and `steam-enums` direct dependencies for user-stats message structs.

### Added - P1 Steam login, token vault and library

- `steamhurst login`: QR login by default, plus optional password login with Steam Guard email
  codes, mobile authenticator codes and mobile/email approval.
- `steamhurst status [--json]`: checks the saved token with a live Steam connection.
- `steamhurst library [--json]`: lists owned games from Steam licenses and PICS data, sorted by
  name.
- `steamhurst logout [--json]`: removes the saved session.
- Token vault: OS keyring when available; encrypted local file fallback with Argon2id and
  XChaCha20-Poly1305 and a passphrase. `--no-keyring` forces the file vault.
- Session secrets are redacted in debug output; raw tokens are never printed.
- Unit tests for encryption, tampering, wrong passphrases, redaction and PICS parsing; CLI
  tests for missing-session and logout paths.

### Added - P0 foundation

- Rust binary crate `steamhurst` with `doctor [--json]` and `--version`.
- Local data and config folder rules for Windows, Linux and macOS with environment overrides.
- URL credential redaction helper and typed errors.
- Unit, CLI subprocess tests and CI for Windows/Linux plus a Linux ARM64 build job.
- Documentation, MIT licence, security policy and contribution notes.

P2 and P3 are implemented; live account checks are pending. Release v0.1.0 is published. The
optional Android APK wrapper plan was dropped.

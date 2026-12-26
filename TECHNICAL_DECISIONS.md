# Technical Decisions

## TD-001 - Rust single codebase for PC and Linux ARM64

- **Status:** Accepted
- **Decision:** Build one Rust core and CLI that compiles for Windows x64, Linux x64 and Linux
  ARM64. The same code runs on a PC and on Linux ARM64 devices, including portable Linux
  runtimes and emulators.
- **Reason:** One binary, low memory, no webview or bundled .NET runtime. Rust Steam protocol
  libraries are now available.

## TD-002 - Steam protocol crates

- **Status:** Accepted (P1)
- **Decision:** Use `steam-auth-rs` 0.1.2 for login, Steam Guard, QR login and token handling,
  and `steam-client-rs` 0.2.0 for the Steam CM connection, licenses and PICS product info.
  Both are MIT-licensed, which matches Steamhurst's MIT licence and avoids LGPL relinking
  duties for static release binaries.
- **Alternatives:** `steamwire` and `steamkit-rs` are LGPL-2.1-only and have more SteamKit2
  parity. They were not chosen for the first protocol layer because of static-link licence
  obligations.
- **Containment:** The crates are used only in `steam.rs` and `library.rs` helpers. Commands
  use Steamhurst types (`Session`, `LibraryGame`, `LibraryReport`). This keeps a later switch
  possible.
- **Limit and P3 update:** `steam-client-rs` does not expose the legacy user-stats service.
  P3 defines the needed `prost` message structs locally and sends `ClientGetUserStats` and
  `ClientStoreUserStats2` through its public `send_request_and_wait`. `steam-enums` supplies
  the message IDs. No protocol crate change was needed. Live verification is still pending.

## TD-003 - CLI first; native Android wrapper dropped

- **Status:** Dropped (Android wrapper plan removed by the owner)
- **Decision:** Ship the cross-platform CLI and the native desktop UI. Do not build an Android
  APK wrapper. Targets are desktop (Windows and Linux) and portable Linux ARM64.

## TD-004 - Local data and config folders with environment overrides

- **Status:** Accepted
- **Decision:** Data and config live in the OS user folders and never in the repository.
  `STEAMHURST_DATA_DIR` and `STEAMHURST_CONFIG_DIR` override them for tests and portable use.

## TD-005 - Saved login in the OS keyring with a private file fallback

- **Status:** Accepted and implemented (P1); passphrase vault removed
- **Decision:** Store only refresh tokens and optional Steam Guard machine tokens. Try the OS
  keyring first. If it is missing, save the session in `session.json` in the data folder with
  user-only permissions (0600 on Unix), without a passphrase. The passphrase vault was removed
  because it asked for a password on every start on devices without a keyring and did not
  protect the token from other programs running as the same user. Never save the Steam
  password. Old `vault.bin` files are removed on the next save or logout.

## TD-006 - No telemetry and no remote project server

- **Status:** Accepted
- **Decision:** Steamhurst talks only to Steam and GitHub release checks when requested. It has
  no analytics, crash reporting or cloud sync.

## TD-007 - Redact output at the boundary

- **Status:** Accepted and implemented
- **Decision:** URL credentials are masked and control characters are removed before text
  reaches logs or errors. Secret fields in `Session` are redacted in `Debug` output.

## TD-008 - Idle pacing and local state

- **Status:** Accepted and implemented (P2)
- **Decision:** Idling uses Steam's `games_played` status. Card mode idles one game at a time and
  rotates with random gaps of up to 20 percent around the base interval (default 30 minutes).
  Playtime mode sends up to 32 selected apps together. Playing status refreshes every 15 to 30
  minutes. Reconnects back off from 5 to 300 seconds.
- **State:** `idle_state.json` holds PID, mode, app IDs, current apps, times, status and last
  error. `idle_stop.flag` requests a clean stop. `idle_history.jsonl` stores finished spans.
  None contain tokens. Files use private permissions where the OS supports them.
- **Limit:** Card drop counts are not read from Steam yet. Card mode uses time-based rotation.

## TD-009 - Achievement confirmation, batching and anti-cheat block

- **Status:** Accepted and implemented (P3)
- **Decision:** Achievement changes require a preview naming the game and every selected
  achievement plus the exact typed phrase `UNLOCK <app_id> <names>`, or explicit `--yes`.
  The live lock state is checked again before sending. Changes go in batches of 1 to 10
  (default 5) with only the confirmed achievement bits set; `explicit_reset` stays false.
- **Anti-cheat:** A conservative built-in list of anti-cheat games is refused before any
  change. This is a block list, not a complete database. A later decision can extend it.
- **Limit:** Unlocking achievements is irreversible from this tool. Live protocol behavior
  must be verified with a real account before P3 is marked verified.

## TD-010 - Release packaging and shell completions

- **Status:** Accepted and implemented (P4); first tagged release pending
- **Packaging:** A `v*` tag runs `.github/workflows/release.yml` on Ubuntu 22.04 (older glibc
  baseline for portable Linux devices and emulators). It cross-builds
  Linux x64, Linux ARM64 (GNU cross linker) and Windows x64 (MinGW), packages each archive
  with README, licence and security policy, writes `SHA256SUMS`, smoke-tests `doctor --json`
  for Linux x64 and Linux ARM64 (QEMU), and creates a GitHub release with `gh`. A manual
  dispatch runs the same build and tests with read-only repository permission and uploads
  artifacts without publishing a release.
- **Windows smoke test:** The CI test job runs `doctor --json` on Windows x64 with MSVC. The
  release workflow does not run the MinGW binary on Windows.
- **Completions:** `clap_complete` 4.x generates scripts from the clap command definition via
  `steamhurst completions <shell>`. The crate uses MIT or Apache-2.0.
- **Portable settings:** Data and config already use `STEAMHURST_DATA_DIR` and
  `STEAMHURST_CONFIG_DIR`. Settings import/export is deferred; `settings.json` now exists but
  import/export is not implemented.

## TD-011 - Card drops, playtime and the Steam Web API key

- **Status:** Accepted and implemented (P6); live check pending
- **Decision:** Read remaining card drops from `IPlayerService/GetBadges` (`cards_remaining` on
  non-foil badges) and playtime from `GetOwnedGames`. Both need a free Steam Web API key. The
  key is read from `STEAMHURST_STEAM_API_KEY` or the OS keyring (`api-key set`), never from
  `settings.json`. Request errors strip the URL so the key cannot leak.
- **Idle integration:** Card mode checks drops again at each rotation and removes apps with
  zero remaining drops, unless whitelisted. When no app is left the run ends cleanly with
  reason `no-card-drops`. Without a key, drop counts stay unknown and card mode uses the
  existing time-based rotation.
- **Limit:** `cards_remaining` is not a documented stable field. If Steam stops returning it,
  counts show as unknown. Purchase dates are not read, so the refund guard uses only the 2 hour
  playtime part of Steam's policy; it also only acts when playtime is known.

## TD-012 - Native egui desktop UI with Steam-extracted art

- **Status:** Accepted and implemented (P6); visual and live check pending
- **Decision:** Add an optional `ui` feature with `eframe`/`egui` 0.29 and `image` 0.25. It is
  pure Rust with no webview, Tauri or bundled runtime. `--no-default-features` builds a small
  CLI-only binary. Linux uses X11 (through dlopen); Wayland desktops normally provide XWayland.
- **Artwork:** `artwork.rs` reads the local Steam folder (`STEAMHURST_STEAM_DIR`, OS defaults
  and `libraryfolders.vdf`) and copies hero, cover and logo images from `appcache/librarycache`
  into `data/artwork`. It reads both the older flat names (`<appid>_library_hero.*`,
  `<appid>_library_600x900.*`, `<appid>_logo.*`) and the newer per-app folders
  (`<appid>/<name>` and `<appid>/<content hash>/<name>`). No art downloads.
- **Idling:** The UI spawns the normal `steamhurst idle start --explicit` child process and
  reads `idle_state.json`. The UI sends the unlocked session JSON on the child's stdin with
  `STEAMHURST_SESSION_STDIN=1`, so the child does not read the saved login again. Child stderr goes
  to `idle_child.log` in the data folder. Closing the window leaves a running session alone.

## TD-013 - Safety fail-safes and the provider boundary

- **Status:** Accepted and implemented (P6)
- **Decision:** Selection is a pure function in `policy.rs` over the neutral `model::Game`.
  Rules: blacklist wins; whitelist is always kept; `skip_refundable` skips games under 120
  minutes of recorded playtime; cards mode skips zero drops; `skip_unknown_drops` optionally
  skips unknown counts. Settings live in `settings.json` with no secrets.
- **Modularity:** `GameProvider` and `ProviderRegistry` mark the Steam boundary. A future store
  adds a provider and backend module and fills the same neutral `Game` fields. Policy, CLI
  selection and UI do not depend on Steam network types.

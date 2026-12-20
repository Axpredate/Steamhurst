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

## TD-003 - CLI first, native Android wrapper later

- **Status:** Accepted
- **Decision:** Ship the cross-platform CLI first. An Android wrapper calls the same core only
  after login, idling and achievements are stable.

## TD-004 - Local data and config folders with environment overrides

- **Status:** Accepted
- **Decision:** Data and config live in the OS user folders and never in the repository.
  `STEAMHURST_DATA_DIR` and `STEAMHURST_CONFIG_DIR` override them for tests and portable use.

## TD-005 - Encrypted token vault with passphrase fallback

- **Status:** Accepted and implemented (P1)
- **Decision:** Store only refresh tokens and optional Steam Guard machine tokens. Try the OS
  keyring first. If it is missing, or with `--no-keyring`, use a local file encrypted with
  Argon2id and XChaCha20-Poly1305 with a user passphrase. Never save the Steam password.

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
  `STEAMHURST_CONFIG_DIR`. Settings import/export is deferred because no user settings file
  exists yet.

# Roadmap

**Status:** P0, P1, P2, P3, P4 packaging and P6 (drop counts, fail-safes, desktop UI) are
implemented. P1, P2, P3, card drop counts and the UI need manual checks on a real account and
screen. Release v0.1.0 is published, and v0.1.1 adds the ARM64 AppImage. The repository is
public.

| Phase | Goal | Status |
|---|---|---|
| P0 | Foundation: Rust CLI, local folders, doctor, redaction, tests and CI | Complete |
| P1 | Steam account login, token vault and library list | Implemented; live account test pending |
| P2 | Card farming and playtime idling | Implemented; live account test pending |
| P3 | Achievements with explicit approval | Implemented; live account test pending |
| P4 | Cross-platform releases for PC and Linux ARM64 | Implemented; v0.1.0 published |
| P6 | Drop counts, fail-safes, desktop UI and Steam artwork | Implemented; live and visual check pending |

The optional Android APK wrapper (old P5) was dropped. Steamhurst targets desktop and portable
Linux ARM64 with the CLI and the desktop UI only.

## P0 - Foundation

**Status:** Complete.

- Rust binary crate `steamhurst` with clap-based CLI.
- `steamhurst doctor [--json]` checks data and config folders without touching Steam.
- Local data and config folder rules for Windows, Linux and macOS, with environment overrides.
- URL credential redaction helper used in text output.
- Unit tests, subprocess CLI tests, formatting, clippy and CI on Windows and Linux, plus a
  Linux ARM64 build job.
- Project documentation, licence, security policy and changelog.

**Completion criteria met:** `cargo fmt --check`, `cargo clippy -D warnings` and tests pass;
doctor creates only its own data/config folders; no network or account code is present in P0.

## P1 - Steam account and library

**Status:** Implemented. Live login with a real Steam account is not yet tested by automation.

- Uses the MIT-licensed `steam-auth-rs` and `steam-client-rs` crates (see TD-002).
- QR login by default, shown as a terminal QR code and link for the Steam mobile app.
- Password login is optional. Steam Guard supports email codes, mobile authenticator codes and
  mobile/email approval. The password stays in memory only and is never saved.
- Token vault: OS keyring when available, or an encrypted file with a passphrase. The file uses
  Argon2id key derivation and XChaCha20-Poly1305. Raw tokens never appear in logs or errors.
- `steamhurst login`, `steamhurst status`, `steamhurst library [--json]`,
  `steamhurst logout`.
- Library loading reads Steam licenses, PICS package info and app info, keeps apps of type
  `game`, removes duplicates and sorts by name.
- Tests use local fixtures and fake failures. CI never logs in to a real Steam account.

**Remaining verification:** run `steamhurst login`, `status` and `library` once on a real
account on each target. A QR session start was tested against the live Steam auth endpoint.

## P2 - Card farming and playtime

**Status:** Implemented. Live account check pending.

- `idle start`, `idle status`, `idle stop` and `idle history` commands with JSON output.
- Card mode idles one game at a time and rotates in order with random gaps around the base
  interval. Playtime mode shows up to 32 selected games together.
- Safe pacing: 15 to 30 minute playing heartbeats, randomised card rotation, reconnect backoff
  from 5 seconds up to 300 seconds and no tight retry loop.
- Clean stop on duration end, `idle stop`, Ctrl+C or an unrecoverable error. Stop clears the
  playing status and logs off.
- Local state and JSONL history in the data folder; no tokens are stored there.
- Tests cover the scheduler, rotation bounds, duration end, backoff, state/history files and
  offline CLI paths.

**Remaining verification:** idle a chosen game and stop cleanly on each target. Card drop
counts now refresh at each rotation when a Steam Web API key is set (P6). Network loss
recovery needs one live check.

## P3 - Achievements

**Status:** Implemented. Live account check pending.

- `achievements list <APP_ID>` reads the Steam schema, definitions and lock state.
- `achievements unlock <APP_ID> --id NAME` shows the game and exact achievements, requires the
  typed phrase `UNLOCK <app_id> <names>`, and supports `--yes` for explicit script approval.
- Lock state is checked again after confirmation; batches default to 5 and are limited to 10.
- Store failures report the game and exact achievements in the failed batch (result code,
  failed stat IDs or out-of-date stats).
- Anti-cheat games on a conservative built-in list are refused before any change.
- Tests cover schema parsing (including a real captured schema shape), lock joining, selection,
  confirmation binding, bitfield building across batches, protobuf round trips, response errors
  and anti-cheat blocking.

**Remaining verification:** list achievements on a real account; test one safe unlock with the
interactive phrase and one failed/blocked path. Achievement changes cannot be undone from
Steamhurst.

## P4 - Releases and portable packaging

**Status:** Implemented; release v0.1.0 published.

- `.github/workflows/release.yml` runs on tags `v*` and manual dispatch. It builds on Ubuntu
  22.04 for an older glibc baseline: Linux x64, Linux ARM64 (GNU cross linker) and Windows x64
  (MinGW). It packages each with README, licence and security policy, writes `SHA256SUMS`,
  smoke-tests `doctor --json` for Linux x64 and Linux ARM64 (QEMU), and on a tag creates a
  GitHub release. Manual dispatch builds and tests only. The Windows x64 smoke test runs in
  the CI test job.
- `steamhurst completions <bash|elvish|fish|powershell|zsh>` prints shell completions.
- Portable data and config use `STEAMHURST_DATA_DIR` and `STEAMHURST_CONFIG_DIR` (TD-004).
- Settings import/export is deferred: Steamhurst has no user settings file yet. Idle state and
  history are local records, not settings, and contain no tokens.
- Install notes cover checksum checks and Linux ARM64 devices, portable runtimes and emulators.

**Completion criteria:** all three binaries run `doctor` and pass a smoke test; checksums are
published with each release. Manual run `50679336122` built and verified all three archives
and their checksums. Linux x64 and ARM64 smoke tests passed. CI covers Windows x64. Release run
`50873452810` published tag `v0.1.0` with all packages and `SHA256SUMS`; the ARM64 AppImage
is added in v0.1.1. The packaged Windows MinGW binary still needs one manual run.

## P6 - Card drop counts, fail-safes, desktop UI and Steam artwork

**Status:** Implemented. Live drop counts and interactive UI use are not tested yet.

- Steam Web API helpers (`drops.rs`): `GetBadges` for remaining card drops, `GetOwnedGames` for
  playtime and names, API key from env or OS keyring, commands `drops` and `api-key`.
- Fail-safe policy (`policy.rs`, `config.rs`, `settings.json`): blacklist, whitelist, refund
  playtime guard (under 2 hours), zero-drop skip, optional strict unknown-drop skip. Card mode
  refreshes drops at rotations and ends when drained.
- Native egui desktop UI (`ui.rs`, `steamhurst gui`): cover grid, Steam hero wallpaper, drop
  and refund badges, filters, farm plan, live idle state, settings window. Optional `ui`
  feature; `--no-default-features` gives a CLI-only binary.
- Local Steam artwork extraction (`artwork.rs`): library folders and `librarycache` images
  copied to the data folder, no downloads.
- Provider boundary (`model.rs`, `provider.rs`) for future stores beyond Steam.
- Tests cover the new pure logic and offline CLI paths. Interactive UI and live API responses
  still need manual checks.

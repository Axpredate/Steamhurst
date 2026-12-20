# Roadmap

**Status:** P0 and P1 are implemented. P1 needs a manual login test on a real account.

| Phase | Goal | Status |
|---|---|---|
| P0 | Foundation: Rust CLI, local folders, doctor, redaction, tests and CI | Complete |
| P1 | Steam account login, token vault and library list | Implemented; live account test pending |
| P2 | Card farming and playtime idling | Planned |
| P3 | Achievements with explicit approval | Planned |
| P4 | Cross-platform releases for PC and Linux ARM64 | Planned |
| P5 | Optional Android app wrapper | Planned |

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

- Select games to idle, start and stop from the CLI, and show live status.
- Card farming order and playtime mode with safe request limits and random gaps.
- Stop cleanly so Steam shows the account as offline or not playing.
- No hidden launching of game executables and no interaction with anti-cheat games.
- Tests cover scheduling, stop/resume, rate limits and failure recovery.

**Completion criteria:** idle a chosen game and stop on all targets; card drops are detected
when the account owns eligible cards; network loss reconnects without a tight retry loop.

## P3 - Achievements

- List achievements and lock state for owned games.
- Unlock only after an explicit confirmation that names the game and achievements.
- Bounded batches with pause and stop controls.
- Never unlock achievements in games protected by anti-cheat unless the owner explicitly
  accepts the risk in a later decision.

**Completion criteria:** preview and confirmation flow tested; no achievement changes happen
without approval; failure reports the exact game and achievement.

## P4 - Releases and portable packaging

- Release binaries for Windows x64, Linux x64 and Linux ARM64.
- Checksums and simple install notes for Linux ARM64 environments, including emulators.
- Portable config option and shell completions.
- Optional import/export of settings without tokens.

**Completion criteria:** all three binaries run `doctor` and pass a smoke test; checksums are
published with each release.

## P5 - Optional Android wrapper

- Thin native Android UI around the Rust core for direct APK install on Android devices.
- Foreground service with a clear notification and Android Keystore token storage.
- Not started until the CLI core is stable.

# Roadmap

**Status:** P0 complete; P1 not started.

| Phase | Goal | Status |
|---|---|---|
| P0 | Foundation: Rust CLI, local folders, doctor, redaction, tests and CI | Complete |
| P1 | Steam account login, token vault and library list | Planned |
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
doctor creates only its own data/config folders; no network or account code is present.

## P1 - Steam account and library

- Choose and document the Steam protocol crate (see TD-002). Review its licence and API first.
- Login with a QR code by default. Password login only when needed, never saved as plaintext.
- Steam Guard (email, TOTP, mobile confirmation) handling with clear prompts.
- Encrypted token vault with a passphrase fallback when no desktop keyring exists, for example
  on portable Linux devices. OS keyring when available.
- `steamhurst login`, `steamhurst status`, `steamhurst library [--json]` commands.
- No password in logs, config, crash output or command history.
- Tests use a mock transport. CI never logs in to a real Steam account.

**Completion criteria:** can log in on Windows x64, Linux x64 and Linux ARM64; restart with
the saved token without the password; library list is correct; no secret appears in files or
debug output.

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

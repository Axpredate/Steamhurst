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
- **Limit:** `steam-client-rs` does not expose the official Steam user-stats service. P3 can
  use its generic unified/protobuf request methods with additional message definitions, or a
  protocol layer can replace this dependency if needed.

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

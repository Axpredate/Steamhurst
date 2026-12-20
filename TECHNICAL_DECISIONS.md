# Technical Decisions

## TD-001 - Rust single codebase for PC and Linux ARM64

- **Status:** Accepted
- **Decision:** Build one Rust core and CLI that compiles for Windows x64, Linux x64 and Linux
  ARM64. The same code runs on a PC and on Linux ARM64 devices, including portable Linux
  runtimes and emulators.
- **Reason:** One binary, low memory, no webview or bundled .NET runtime. Rust Steam protocol
  libraries are now available.

## TD-002 - Steam protocol crate is chosen before P1

- **Status:** Open
- **Context:** `steamwire` and `steamkit-rs` are Rust ports of SteamKit2 and are licensed
  LGPL-2.1. `steam-client-rs` is MIT but smaller and less complete. Steamhurst is MIT.
- **Decision needed before P1:** confirm whether a statically linked LGPL dependency creates
  release obligations the owner accepts, or use an MIT library, or split the protocol layer.
  The protocol crate is hidden behind an internal interface so this choice stays contained.

## TD-003 - CLI first, native Android wrapper later

- **Status:** Accepted
- **Decision:** Ship the cross-platform CLI first. An Android wrapper calls the same core only
  after login, idling and achievements are stable.

## TD-004 - Local data and config folders with environment overrides

- **Status:** Accepted
- **Decision:** Data and config live in the OS user folders and never in the repository.
  `STEAMHURST_DATA_DIR` and `STEAMHURST_CONFIG_DIR` override them for tests and portable use.

## TD-005 - Encrypted token vault with passphrase fallback

- **Status:** Accepted for P1
- **Decision:** Store only refresh tokens, encrypted at rest. Use the OS keyring when available
  and an encrypted local file with a user passphrase on devices without a desktop keyring or
  headless Linux. Never save
  the Steam password.

## TD-006 - No telemetry and no remote project server

- **Status:** Accepted
- **Decision:** Steamhurst talks only to Steam and GitHub release checks when requested. It has
  no analytics, crash reporting or cloud sync.

## TD-007 - Redact output at the boundary

- **Status:** Accepted (P0 implemented)
- **Decision:** URL credentials are masked before text reaches logs or errors. Future protocol
  modules must pass debug text through the same redaction helper.

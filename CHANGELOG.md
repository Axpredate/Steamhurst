# Changelog

All notable changes to Steamhurst are recorded here.

## [Unreleased]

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

No card farming, playtime idling or achievement features exist yet.

# Testing Strategy

**Status:** P0 implemented.

## Principles

- CI never uses a real Steam account and never contacts Steam live.
- Secrets never appear in test fixtures, snapshots or logs.
- Every platform target gets at least a build check.
- Tests that need a linker and full runtime are run by CI; local `cargo check` catches type
  errors when a local linker is missing.

## P0 tests

- Unit tests in `redact.rs`: URL credential masking, multiple URLs, control characters.
- Unit tests in `paths.rs`: default folders are absolute.
- Unit test in `main.rs`: clap CLI definition is valid.
- Subprocess tests in `tests/cli.rs`: `--version`, `doctor --json` with temporary overridden
  folders, and help output.

## Commands

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- doctor --json
```

## Planned P1 and later

- Mock Steam transport for login, Steam Guard and reconnects.
- Vault tests: wrong passphrase, tampered ciphertext, restrictive permissions, missing keyring
  fallback.
- Redaction tests across all error paths.
- Idle scheduler tests with a fake clock: pacing, stop, network loss, resume.
- Achievement tests: preview required, confirmation binding, batch limits.
- Security tests for private files not tracked and no personal paths in public files.
- Cross-build jobs: Linux x64, Linux ARM64 and Windows x64.

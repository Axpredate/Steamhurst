# Testing Strategy

**Status:** P0 and P1 are implemented.

## Principles

- CI never uses a real Steam account and never contacts Steam live.
- Secrets never appear in test fixtures, snapshots or logs.
- Every platform target gets at least a build check.
- Full tests need a linker and run in CI. A local Windows GNU build can run them when a
  MinGW linker is present.

## Current tests

- `redact.rs`: URL credential masking, multiple URLs, control characters.
- `paths.rs`: default folders are absolute.
- `session.rs`: secret redaction in `Debug`; version and empty-token checks.
- `vault.rs`: encrypt/decrypt round trip, plaintext not present in file, wrong passphrase,
  tampering, short passphrase rejection, file save/load/clear using a temporary folder and
  no keyring access.
- `library.rs`: package `appids` extraction for string, numeric and nested forms; game type
  filter; sorting and deduplication.
- `main.rs`: clap CLI definition is valid.
- `tests/cli.rs`: `--version`, `doctor --json` with temporary overridden folders, help output,
  `status` without a session, and `logout` without a session. These subprocess tests do not
  contact Steam.

## Commands

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked -- doctor --json
```

## Live checks that automation does not cover

- Real QR or password login with a Steam account, including Steam Guard.
- Reusing the saved token for `status` and `library`.
- The exact library list against a real account.
- Windows, Linux and Linux ARM64 runs with a real keyring or passphrase vault.

A manual check should confirm that `steamhurst login` prints a QR code, `status` reports the
account, and `library` lists owned games. Logs or issues must not include tokens.

## Planned P2 and P3 tests

- Idle scheduler tests with a fake clock: pacing, stop, network loss, resume.
- Achievement tests: preview required, confirmation binding, batch limits.
- Security tests for private files not tracked and no personal paths in public files.
- Cross-build jobs: Linux x64, Linux ARM64 and Windows x64.

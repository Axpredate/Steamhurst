# Testing Strategy

**Status:** P0, P1, P2, P3 and P4 packaging are implemented.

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
- `vault.rs`: save through `save_best` falls back to a private file when the keyring is off,
  load returns the same session, clear removes files, old `vault.bin` is removed on save and
  clear, and a damaged `session.json` is rejected. Uses a temporary folder and no keyring.
- `library.rs`: package `appids` extraction for string, numeric and nested forms; game type
  filter; sorting and deduplication.
- `idle.rs`: plan validation and deduplication, card rotation order and jitter bounds, playtime
  heartbeat, duration finish, reconnect backoff, state/history round trip, stale state and
  damaged state files.
- `achievements.rs`: real-shape binary KV schema parsing and display strings, unlock join,
  locked selection and errors, exact confirmation binding, bitfield building and preserve-bits
  across batches, bit range check, protobuf round trips, store response errors and anti-cheat
  blocking.
- `main.rs`: clap CLI definition is valid.
- `tests/cli.rs` (11 tests): `--version`, `doctor --json` with temporary overridden folders,
  help output, shell completions for all supported shells and rejection of an unknown shell,
  `status`/`logout` without a session, idle empty status/history/stop, idle plan validation
  before login, saved idle state stop flag, and offline achievement errors. These subprocess
  tests do not contact Steam.

Current total: 33 library tests, 1 main test and 11 CLI tests (45 tests).

A temporary local check also parsed a captured 46-achievement schema from Steam. That fixture
is not committed.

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
- `idle start` with cards and playtime modes, `idle status`, `idle stop` and history on a real
  connection, including one network loss if possible.
- `achievements list` on a real account and one safe interactive unlock path. Check that a
  blocked anti-cheat game fails before confirmation.
- Windows, Linux and Linux ARM64 runs with a real OS keyring or the private session file.

A manual check should confirm that `steamhurst login` prints a QR code, `status` reports the
account, `library` lists owned games, idling clears the playing status on stop, and achievement
preview matches the typed phrase. Logs or issues must not include tokens. Achievement changes
can be permanent, so use a test-safe game and small list.

## CI and publication checks

- CI tests and clippy run on Windows and Linux; `doctor --json` runs on both. Build jobs cover
  Linux ARM64; release packaging covers Linux x64, Linux ARM64 and Windows x64.
- Publication check rejects tracked private planning files and personal profile paths.
- CI never logs in to Steam or changes an account.
- Release workflow YAML was parsed locally. Manual dispatch run `50679336122` passed: it built
  all three packages, ran `doctor --json` smoke tests for Linux x64 and Linux ARM64 (QEMU),
  and wrote `SHA256SUMS`. The downloaded artifact had the three archives, README, licence and
  security policy. All three checksums matched. The release job was skipped as expected.
- The Windows x64 package contains the MinGW release binary. CI runs the `doctor --json`
  smoke test for the Windows x64 MSVC test binary; the packaged MinGW binary is not executed
  by automation yet. A `v*` tag run must still confirm the publish job and a manual install
  check on each target.
- The repository stays private until the owner marks the project complete.

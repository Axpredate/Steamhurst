# Contributing

Steamhurst is a small Rust CLI. Keep changes focused and testable.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- doctor --json
```

Rules:

- Do not commit real Steam tokens, passwords, cookies, `.env` files or personal logs.
- Tests must not log in to a real Steam account or contact Steam.
- New commands must support plain output and `--json` where practical.
- Never print credentials; pass text through `redact` before showing errors or logs.
- Do not copy code from other projects with restrictive licences.
- Record new dependencies and their licences in `TECHNICAL_DECISIONS.md`.

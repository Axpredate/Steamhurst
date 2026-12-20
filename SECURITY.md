# Security and Safety

**Status:** P1 login and token vault are implemented. Idling and achievements are not.

## Scope and risks

Steamhurst automates actions on a user's own Steam account. Automated idling, card farming and
achievement changes can conflict with Valve's rules and can lead to account limits. The user
accepts this risk. Steamhurst must reduce avoidable risk:

- Never store passwords in plaintext.
- Prefer QR login. A password, when entered, stays in memory only.
- Store only refresh tokens and optional Steam Guard machine tokens, encrypted at rest.
- Never print tokens, cookies, passwords or full auth URLs. The QR challenge URL is shown to
  the user for login and is not a saved secret.
- Never send telemetry or account data to a project server. There is no project server.
- Never run game executables or touch anti-cheat protected games.
- Ask before achievement changes and show the exact game and achievements.
- Pace requests and back off on errors; never loop tightly after a failure.
- Stop cleanly so Steam no longer shows the account as playing.

## Token vault (implemented)

- Steamhurst first tries the OS keyring: Windows Credential Manager, macOS Keychain or Linux
  Secret Service.
- If the keyring is unavailable, or when the user passes `--no-keyring`, Steamhurst writes
  `vault.bin` in the data folder. A user passphrase (at least 8 characters) is stretched with
  Argon2id (default parameters: 19 MiB, 2 passes, 1 lane) and used with XChaCha20-Poly1305.
- The vault file contains a `SHV1` header, a random 16-byte salt, a random 24-byte nonce and
  authenticated ciphertext. A wrong passphrase and a damaged file give the same error.
- Vault and session files get user-only permissions where the OS supports them. Copies of the
  derived key are zeroed after use.
- The vault never contains the Steam password. Session `Debug` output redacts both token fields.
- Keyring mode stores the session JSON in the keyring and a small `session.json` file with only
  the backend name, account name and Steam ID. `logout` removes both.
- Failed keyring calls fall back to the encrypted vault file.

## Logging and redaction

- URL credentials become `***@` through `redact::redact_url_credentials`.
- Error messages pass through `redact::redact` before printing.
- Steam library errors show messages only; raw protocol messages and tokens are not logged.
- Debug output must not include raw auth messages or token values.

## Network and dependencies

- TLS is required for all HTTPS and WebSocket endpoints.
- Steam CM connections use the protocol libraries' encryption.
- P1 uses the MIT-licensed `steam-auth-rs` and `steam-client-rs` crates. Other dependencies
  are reviewed for maintenance, licence and size. See TD-002.
- No paid API, cloud service or external AI model is required.

## Reporting a problem

Do not open a public issue with tokens, account names, cookies or private logs. Use GitHub's
private vulnerability reporting on the repository. For non-security bugs, remove personal data
before posting logs.

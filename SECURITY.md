# Security and Safety

**Status:** P0 foundation. Account handling is not implemented yet.

## Scope and risks

Steamhurst automates actions on a user's own Steam account. Automated idling, card farming and
achievement changes can conflict with Valve's rules and can lead to account limits. The user
accepts this risk. Steamhurst must reduce avoidable risk:

- Never store passwords in plaintext.
- Prefer QR login. If a password is entered, keep it in memory only.
- Store only refresh tokens, encrypted at rest.
- Never print tokens, cookies, passwords or full auth URLs.
- Never send telemetry or account data to a project server. There is no project server.
- Never run game executables or touch anti-cheat protected games.
- Ask before achievement changes and show the exact game and achievements.
- Pace requests and back off on errors; never loop tightly after a failure.
- Stop cleanly so Steam no longer shows the account as playing.

## Token vault (planned, P1)

- Default: OS keyring (Windows Credential Manager, macOS Keychain, Linux Secret Service) when
  available.
- Fallback for devices without a desktop keyring and for headless Linux: a local encrypted
  vault file. A user passphrase is
  stretched with Argon2id and used with an authenticated cipher (for example XChaCha20-Poly1305).
- The vault file contains only tokens and non-secret metadata. It never contains the Steam
  password.
- File permissions are restricted to the current user where the OS supports it.
- Unlock failures return a clear message without printing secrets.

## Logging and redaction

- P0 includes `redact::redact` and `redact_url_credentials`; URL credentials become `***@`.
- Future logs pass through redaction before writing. Debug output must not include raw auth
  messages or token values.

## Network and dependencies

- TLS is required for all HTTPS and WebSocket endpoints.
- Steam CM connections use the protocol library's encryption.
- Every dependency is reviewed for maintenance, licence and transitive size. Protocol library
  licence choice is recorded in TD-002 before P1 starts.
- No paid API, cloud service or external AI model is required.

## Reporting a problem

Do not open a public issue with tokens, account names, cookies or private logs. Use GitHub's
private vulnerability reporting on the repository. For non-security bugs, remove personal data
before posting logs.

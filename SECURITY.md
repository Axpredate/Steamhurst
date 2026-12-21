# Security and Safety

**Status:** P1 login and token vault, P2 idling, P3 achievements and P4 release packaging are
implemented.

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
- Block achievement changes by default for known anti-cheat games.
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

## Idling (implemented)

- `idle start` sends only the Steam playing status through `games_played`. It never launches game
  executables and never touches game files.
- Card rotations use random gaps of up to 20 percent around the base interval. Playing status
  refreshes every 15 to 30 minutes.
- Reconnects back off from 5 seconds up to 300 seconds and stop when `idle stop` asks or the
  duration ends.
- Stop, Ctrl+C, duration end and unrecoverable errors clear the playing status and log off.
- `idle_state.json`, `idle_stop.flag` and `idle_history.jsonl` contain app IDs, times and status
  only. They never contain tokens.

## Card drops, playtime and the desktop UI (implemented)

- `drops.rs` calls only Steam Web API hosts (`api.steampowered.com`). The optional API key comes
  from `STEAMHURST_STEAM_API_KEY` or the OS keyring and is never written to `settings.json`,
  logs or errors. Request errors strip the URL so query keys cannot leak.
- `settings.json` holds app ID lists and idle defaults only. Extracted artwork is copied from
  the local Steam cache to the data folder; nothing is downloaded for art.
- The desktop UI keeps the session in memory only. An encrypted vault session needs its
  passphrase in the unlock screen. The page never displays or logs tokens.
- The UI starts idling through the normal `idle start --explicit` child process. Interactive
  users see refund-risk marks and can whitelist or blacklist games; `--explicit` is an explicit
  choice to skip the automatic filter for that run.
- The refund guard uses playtime only. It cannot see purchase dates, so it is a warning, not a
  refund guarantee.

## Achievements (implemented)

- Reads use `ClientGetUserStats`. Changes use `ClientStoreUserStats2` with `explicit_reset`
  false and only set bits for the confirmed achievements.
- A preview lists the game and every selected achievement before confirmation.
- Interactive confirmation requires the exact phrase `UNLOCK <app_id> <names>`. `--yes` is the
  explicit non-interactive approval path. The lock state is checked again before sending.
- Batches default to 5 and are limited to 1 to 10. Errors report the game and batch items.
- A conservative anti-cheat list blocks changes by default. This list is not exhaustive; do not
  assume an unlisted game is safe.

## Releases (implemented)

- The repository stays private until the owner marks the project complete.
- Release archives hold only the binary, README, licence and this policy. They hold no account
  data, state, history or tokens.
- Each release includes `SHA256SUMS`. Check it before you run a downloaded binary.
- The release workflow runs on `v*` tags and on manual dispatch. Manual runs only build and
test packages; they have read-only repository permission. Only the tag release job uses
  `contents: write`. It does not use Steam credentials.
- The first tagged release is not published yet.

## Logging and redaction

- URL credentials become `***@` through `redact::redact_url_credentials`.
- Error messages pass through `redact::redact` before printing.
- Steam library errors show messages only; raw protocol messages and tokens are not logged.
- Debug output must not include raw auth messages or token values.

## Network and dependencies

- TLS is required for all HTTPS and WebSocket endpoints.
- Steam CM connections use the protocol libraries' encryption.
- Steam protocol crates are MIT-licensed: `steam-auth-rs`, `steam-client-rs`, `steam-enums`
  and `prost`. `clap_complete` uses MIT or Apache-2.0. Other dependencies are reviewed for
  maintenance, licence and size. See TD-002.
- No paid API, cloud service or external AI model is required.

## Reporting a problem

Do not open a public issue with tokens, account names, cookies or private logs. Use GitHub's
private vulnerability reporting on the repository. For non-security bugs, remove personal data
before posting logs.

# Changelog

All notable changes to Steamhurst are recorded here.

## [0.2.7] - 2026-12-26

### Changed - no vault passphrase; the window saves the login on its own

- Removed the vault passphrase setup and unlock screens from the window and the command line,
  and removed the `login --no-keyring` option. When the OS keyring is available (Windows),
  nothing changes.
- When the OS keyring is missing (for example on DroidDeck), the login is saved in
  `session.json` in the data folder with user-only permissions (0600 on Linux), with no
  password prompt. An old encrypted `vault.bin` is no longer read and is removed on the next
  save or logout; sign in once again after the update.
- Removed the `argon2` and `chacha20poly1305` dependencies; the passphrase vault is gone.

## [0.2.6] - 2026-12-26

### Fixed - game covers on newer Steam, and idling from the window with a vault login

- Game covers, hero images and logos now load from the Steam cache layouts that newer
  Steam clients use: `<appid>/<name>` and `<appid>/<hash>/<name>` under
  `appcache/librarycache`. The older flat `<appid>_<name>` files still work. This fixes the
  missing game pictures on DroidDeck, where Steam uses the per-app folders.
- Start and Stop in the window now pass the unlocked login to the idle child process on its
  input. Before, the child tried to read the vault passphrase from a closed input and
  exited at once, so idling did nothing when the login was in an encrypted vault.
- The window now keeps the idle child error output in `idle_child.log` in the data folder
  and shows the last line in the status bar when idling stops with an error.

## [0.2.5] - 2026-12-26

### Fixed - vault passphrase field takes keyboard focus at once

- The new-vault and unlock passphrase fields now take keyboard focus as soon as they
  appear, and ask the window for focus. Typing works without clicking the field first,
  including on DroidDeck where a sign-in without an OS keyring asks for a vault passphrase.
- Enter in the new passphrase field moves to the repeat field; Enter in the repeat field
  saves the login. A failed unlock or save puts focus back on the field.

## [0.2.2] - 2026-12-23

### Fixed - game list after a local sign-in, and achievement calls that never returned

- `achievements list` and `achievements unlock` now work. The Steam client library 0.2.0
  waited for a reply that was only read inside `poll_event`, so the call never returned.
  `steam-client-rs` is now a local copy in `vendor/steam-client-rs` with this fix; see
  `vendor/steam-client-rs/PATCH.md`.

- A local sign-in now loads the game list without a key on Windows. A keyless local helper
  asks the running Steam client which apps are owned, then PICS gives the game names and
  keeps only games. It needs the Steam client running and signed in on this PC. The helper
  uses the Steam client library that Steam already has (`steamclient64.dll`) and the
  account's cached package list (`appcache/packageinfo.vdf`) for candidate app IDs. It works
  offline and does not touch the Steam client session.
- With a Steam Web API key, `library`, the desktop window and `idle start` now read the owned
  games from the Steam Web API. A local sign-in shares its token with the running Steam client,
  and Steam does not send the license list to that second connection.
- When the local helper cannot run, the game list falls back to the Steam Web API key. When
  that is missing too, the message names the cause and asks to start Steam or add a key in
  Settings.
- The license list is now read with the package tokens from the licenses, and PICS access
  tokens are requested for packages and apps that need them. This fixes an empty game list when
  Steam does send the license list (QR sign-in).
- The license list wait is now 5 seconds (was 25 seconds).
- The Windows installer now finds an older Steamhurst and replaces it in place. It has no
  folder page, so the user cannot pick a second folder. It also removes an old copy in
  another folder, so a PC does not keep two versions.

## [0.2.1] - 2026-12-22

### Added - sign in with the Steam account on this PC (Windows)

- The sign-in screen now finds the accounts in the local Steam client and lists them, with the
  account in use marked **In use now**. Press **Continue as ...** to sign in. No QR code or
  password is needed. **Check Steam again** refreshes the list.
- Steamhurst reads the active account from the Steam client settings and decrypts that account's
  saved refresh token with Windows DPAPI (current user only). The token is never shown or logged
  and is saved in the same keyring or vault as a QR sign-in.
- New CLI flag `steamhurst login --local` uses the account signed in to the Steam client on this
  PC.
- Steam folder detection on Windows now also uses the Steam path from the registry, so libraries
  on other drives are found.

## [0.2.0] - 2026-12-22

### Added - simpler desktop UI and a no-admin Windows installer

- New desktop layout with a left sidebar and three pages:
  Home (one-click Start/Stop, live idling card, getting-started checklist, quick stats, two
  big mode cards, top-10 games with card drops, safety rules), Your games (cover grid, search,
  filters, hero preview, whitelist and blacklist, Start idling) and Settings (account and
  Sign out, Steam Web API key, lists, Steam folders and About). Status bar at the bottom.
- Windows installer is now per-user: installs to `%LOCALAPPDATA%\Programs\Steamhurst` without
  an administrator prompt, adds Start Menu and Desktop shortcuts, registers an uninstall entry
  under the current user, and opens Steamhurst when install finishes.

## [0.1.2] - 2026-12-22

### Added - Windows installer and sign-in inside the desktop window

- Windows installer `steamhurst-windows-x64-setup.exe`, built with NSIS: installs to
  `C:\Program Files\Steamhurst`, adds Start Menu and Desktop shortcuts, and registers an uninstall
  entry. `SHA256SUMS` now also covers the installer.
- QR sign-in inside the desktop window: **Show QR code** draws the Steam QR code, waits for the
  scan and saves the session in the OS keyring. When the keyring is missing, the window asks for
  a vault passphrase. The saved session loads at start and the library refreshes on its own.
- **Sign out** in the Settings window. Steam Web API key setup and removal already live there.
- Windows: double-clicking `steamhurst.exe` opens the desktop app instead of printing help and
  closing the console. If the window cannot open, a message box shows the error instead of
  closing without a message.

## [0.1.1] - 2026-12-22

### Added - ARM64 AppImage

- `steamhurst-linux-arm64.AppImage` in the release workflow, built with appimagetool and the
  type2 ARM64 runtime. It starts the desktop app with no arguments, or the CLI with arguments.
  Added desktop entry, AppRun and icon under `packaging/`. Smoke test unpacks the AppImage and
  runs `doctor --json` under QEMU.

## [0.1.0] - 2026-12-21

### Added - P6 card drop counts, safety fail-safes and desktop UI

- Remaining card drops per game through the Steam Web API (`GetBadges`, `cards_remaining`) and
  total playtime through `GetOwnedGames`. New `drops`, `api-key set|status|clear` commands. The
  key is stored in the OS keyring or `STEAMHURST_STEAM_API_KEY` and never printed.
- Safety fail-safes in `settings.json`: blacklist, whitelist, low-playtime refund guard (under
  2 hours, default on) and optional strict unknown-drop skip. `idle start` prints skipped games
  and reasons; `--explicit` skips the filter. Card mode re-checks drops at rotations, removes
  drained games and ends with `no-card-drops` when none remain. `idle state` saves last known
  drop counts.
- Desktop UI (`steamhurst gui`, alias `ui`) with egui: game card grid, Steam hero wallpaper,
  drop/playtime/refund badges, search and filters, farm plan panel, live idle status, and a
  settings window for the API key and app lists. Optional feature `ui` (default on).
- Steam artwork extraction (`artwork.rs`, `artwork <APP_ID>`): finds Steam folders and
  `libraryfolders.vdf`, copies cached hero, cover and logo art into `data/artwork` without
  network downloads.
- Provider boundary: neutral `model::Game`, `provider::GameProvider` and `ProviderRegistry`,
  so another store can be added without changing policy or UI.
- Offline tests for drop JSON parsing, policy rules, settings, artwork extraction, provider
  registry, UI helpers and CLI artwork paths. Total 67 tests.

### Added - P4 release packaging and shell completions

- `.github/workflows/release.yml` for `v*` tags: Linux x64, Linux ARM64 and Windows x64
  packages, `SHA256SUMS`, `doctor --json` smoke tests for Linux x64 and Linux ARM64 (QEMU), and
  a GitHub release. Windows x64 smoke tests run in CI. Release v0.1.0 is published.
- `steamhurst completions <bash|elvish|fish|powershell|zsh>`.
- README install steps, checksum checks and Linux ARM64 portable notes.

### Added - P2 card farming and playtime idling

- `steamhurst idle start`, `idle status`, `idle stop` and `idle history` commands with JSON
  output. Card mode rotates one game at a time with paced random gaps; playtime mode idles up
  to 32 games together.
- Playing heartbeats every 15 to 30 minutes, reconnect backoff from 5 to 300 seconds, clean stop
  on duration end, stop flag, Ctrl+C and unrecoverable errors, plus local state and history.
- Card drop counts are not queried from Steam yet; card mode uses time-based rotation.

### Added - P3 achievements with explicit approval

- `steamhurst achievements list <APP_ID> [--json]` and
  `steamhurst achievements unlock <APP_ID> --id NAME [--id NAME]` with preview, exact typed
  confirmation phrase, `--yes` script path and bounded batches (1 to 10, default 5).
- Achievement schema parsing, lock-state join, stat bitfield updates and response error reports
  naming the game and failed batch achievements.
- Conservative default anti-cheat block list for achievement changes.
- `prost` and `steam-enums` direct dependencies for user-stats message structs.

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

P2 and P3 are implemented; live account checks are pending. Release v0.1.0 is published. The
optional Android APK wrapper plan was dropped.

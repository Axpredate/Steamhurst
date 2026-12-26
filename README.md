# Steamhurst

A small cross-platform Steam library idler for PCs and Linux ARM64 devices, including
emulators. Steamhurst is written in Rust and gives one command-line program and a desktop
window on Windows x64, Linux x64 and Linux ARM64. It is a standalone project and is not part
of a wider platform or ecosystem.

**Status:** P2, P3, P4 packaging and the P6 desktop UI with safety fail-safes are implemented.
Commands: `login`, `status`, `library`, `logout`, `idle`, `achievements`, `drops`, `artwork`,
`api-key`, `gui` (alias `ui`), `completions` and `doctor`. Release v0.2.0 adds a simpler
three-page desktop window (Home, Your games, Settings), a per-user Windows installer that
opens the app after install, and sign-in inside the window. Live account checks for idling,
achievements and card drop counts are still pending.
See [ROADMAP.md](ROADMAP.md).

> Steamhurst is not made, endorsed or supported by Valve. Automated Steam idling can conflict
> with Steam's rules and may put an account at risk. Use it only with your own account and at
> your own risk. Read [SECURITY.md](SECURITY.md) first.

## Requirements

- Rust stable 1.88 or newer (for building)
- A Steam account for login and library commands
- Optional: a free Steam Web API key for card drop counts and playtime. Get one at
  <https://steamcommunity.com/dev/apikey> and run `steamhurst api-key set`. The game list
  does not need a key: on Windows, Steamhurst asks the running Steam client for your games
  (the keyless local helper), and a QR sign-in gets it from Steam directly.
- Optional for the desktop app: a desktop session with X11 (Linux) or Windows. Build with
  `--no-default-features` for a small CLI-only binary.
- `doctor` works offline and needs no account

## Build and run

```sh
cargo build --release
cargo run -- doctor
cargo run -- doctor --json
cargo run -- --version
```

The binary is `target/release/steamhurst` (`steamhurst.exe` on Windows).

## DroidDeck and other proot environments

AppImages need FUSE, which proot does not provide. Use the `linux-arm64.tar.gz` package and
run `./steamhurst.sh`, or run the AppImage without FUSE:

```sh
APPIMAGE_EXTRACT_AND_RUN=1 ./steamhurst-linux-arm64.AppImage
```

## Commands

```sh
steamhurst login                     # QR login (recommended); scans with the Steam mobile app
steamhurst login --local             # use the Steam account signed in on this PC (Windows)
steamhurst login --no-keyring        # QR login, save token in an encrypted vault file
steamhurst login --password          # account name, password and Steam Guard
steamhurst status [--json]           # check the saved token with a live Steam connection
steamhurst library [--json]          # list owned games, sorted by name
steamhurst logout [--json]           # remove the saved session from this computer
steamhurst doctor [--json]           # check local folders; never contacts Steam

steamhurst idle start --app 440 --mode cards
steamhurst idle start --app 440 --app 570 --mode playtime --duration-minutes 120
steamhurst idle start --app 440 --explicit    # skip the safety filter for this run
steamhurst idle status [--json]      # read local state; no Steam connection
steamhurst idle stop [--json]        # ask a running session to stop cleanly
steamhurst idle history [--json]     # recent local idle records

steamhurst achievements list 440 [--json]
steamhurst achievements unlock 440 --id ACH_NAME [--id ACH_OTHER]

steamhurst drops [--json]            # remaining card drops for owned games (needs API key)
steamhurst artwork 440 [--json]      # extract Steam art from the local Steam cache
steamhurst api-key set               # save a Steam Web API key in the OS keyring
steamhurst api-key status [--json]
steamhurst api-key clear [--json]
steamhurst gui                       # open the desktop app (alias: steamhurst ui)

steamhurst completions bash          # print shell completions to stdout
```

`login` uses a QR code by default. On Windows, `login --local` (or **Continue as ...** in the
window) uses the account already signed in to the Steam client on this PC. It needs the Steam
client with **Remember my password** turned on. Steamhurst decrypts the saved refresh token for
the current Windows user only, never shows or logs it, and saves it like a QR login. Password
login supports Steam Guard email codes, mobile authenticator codes and mobile/email approval.
The Steam password is never saved. Steamhurst saves only a refresh token and an optional
Steam Guard machine token.

A local sign-in uses the same Steam session as the running Steam client. Steam does not send
the game list to that second connection. On Windows, Steamhurst asks the running Steam client
which apps you own (the **keyless local helper**), so the game list loads without a key while
Steam is running and signed in. The helper uses the Steam client library (`steamclient64.dll`) that Steam already
has, and the account's cached package list for candidate app IDs. It works offline and does
not sign in again or touch the Steam client session. If the helper cannot run (for example
Steam is closed or this is not Windows), Steamhurst
reads the game list with your Steam Web API key instead: add it in **Settings** (or with
`steamhurst api-key set`). A QR sign-in gets the game list from Steam directly.

### Token storage

- Steamhurst tries the OS keyring first: Windows Credential Manager, macOS Keychain or Linux
  Secret Service.
- If the keyring is missing (for example on a portable Linux runtime), Steamhurst uses a local
  encrypted vault file with a passphrase. The file uses Argon2id and XChaCha20-Poly1305.
- Use `steamhurst login --no-keyring` to force the encrypted file vault.

### Idling

`idle start` runs in the foreground until the duration ends, `steamhurst idle stop` is run from
another terminal, or Ctrl+C is pressed. The playing status is always cleared and the client logs
off before exit.

- `--mode cards` idles one selected game at a time. It rotates through the `--app` list with
  random gaps around `--rotate-minutes` (default 30 minutes).
- `--mode playtime` shows up to 32 selected games as playing together.
- The playing status refreshes every 15 to 30 minutes. Connection loss retries with backoff from
  5 seconds up to 300 seconds and does not retry tightly.
- State and history are written to the data folder: `idle_state.json`, `idle_stop.flag` and
  `idle_history.jsonl`. They contain no tokens.
- With a Steam Web API key, `idle start` reads remaining card drops and playtime for the chosen
  apps. Card mode checks drops again at each rotation, removes drained games, and ends cleanly
  when no game is left. Whitelisted games are never removed by a drop check.

### Safety fail-safes

`idle start` and the desktop app apply the same rules before idling. Settings are stored in
`settings.json` in the config folder and contain no secrets:

- **Blacklist** — never idled, even when whitelisted.
- **Whitelist** — always kept, except when blacklisted. Overrides refund and drop checks.
- **Skip refundable** (on by default) — skips games with less than 2 hours of recorded
  playtime. Steam also uses a 14-day purchase limit; Steamhurst does not read purchase dates,
  so this is a playtime-only warning.
- **Cards: skip unknown drops** (off by default, or `--strict-drops`) — skips games when Steam
  has no drop count for them. Needs a Steam Web API key; unknown counts do not block by default.
- `--explicit` skips the filter for one run. `idle start` prints every skipped game and the
  reason. The UI also shows a refund-risk mark and a blacklist/whitelist control for each game.

### Card drops and the Steam Web API key

`steamhurst drops` and the UI read `IPlayerService/GetBadges` for remaining card counts
(`cards_remaining`) and `GetOwnedGames` for total playtime. Both need a free Steam Web API key.
The key is read from `STEAMHURST_STEAM_API_KEY` or saved in the OS keyring with
`steamhurst api-key set`. It is never printed, logged or written to `settings.json`. If the key
is missing, drop counts are shown as unknown and the playtime refund guard cannot act.

### Desktop app

`steamhurst gui` opens a desktop window built with egui (pure Rust, no webview). The window
has three pages in a left sidebar:

- **Home**: one-click Start/Stop with a live idling card (current games, time, drops), a
  getting-started checklist, quick stats, two big mode cards (Farm trading cards or Boost
  playtime), minutes per game, stop-after limit, safety rules and a top-10 list of games with
  card drops for quick ticking.
- **Your games**: cover artwork grid with search and filters (all, has drops, warnings,
  whitelisted, selected), a hero wallpaper and facts for the previewed game, whitelist and
  blacklist buttons, and a Start idling button in the filter row.
- **Settings**: Steam account and Sign out, Steam Web API key (saved in the OS keyring),
  whitelist and blacklist app IDs, detected Steam folders, and an About card.
- Sign-in inside the window (Windows): Steamhurst finds the accounts in the local Steam client
  and lists them, with the account in use marked **In use now**. Press **Continue as ...** to
  sign in without a QR code. Press **Check Steam again** to refresh the list. On Windows, the
  game list loads from the running Steam client, so no key is needed. Other systems use the QR
  code.
- Sign-in inside the window with QR: press **Show QR code**, scan it with the Steam mobile app
  (Steam Guard > Sign in with QR code), and approve the sign-in. The token is saved in the OS
  keyring. When the keyring is missing, the window asks for a vault passphrase instead.
- A bottom status bar shows the latest message, and a Refresh button sits in the top bar.
- An existing session from the OS keyring or the encrypted vault loads at start and the
  library refreshes on its own.

The UI starts idling as the normal `steamhurst idle start --explicit` child process, so state,
stop and history stay in one place. The window passes its unlocked login to the child on its
input, so a login in the encrypted vault does not ask for the passphrase again. Closing the
window does not stop a running session; use Stop or `steamhurst idle stop`. The desktop app was compile-checked and tested offline only;
interactive use and the look need a manual check on a real screen.

### Steam artwork

`steamhurst artwork <APP_ID>` finds Steam in the `STEAMHURST_STEAM_DIR` override, the normal
OS install folder, and `steamapps/libraryfolders.vdf` library folders. It looks in
`appcache/librarycache` for the art files Steam caches there. It reads the newer per-app
layout (`<appid>/<name>` and `<appid>/<hash>/<name>`, for example
`<appid>/<hash>/library_600x900.jpg`, `library_hero.jpg` and `logo.png`) and the older flat
layout (`<appid>_library_600x900.jpg`, `<appid>_library_hero.jpg`, `<appid>_logo.png`).
The files are copied to the data folder. It never downloads art from the network. If Steam
has not cached the images yet, start Steam and open the game page once, then retry.

### Extending beyond Steam

Steam is the first provider. Commands, policy and UI use the neutral `model::Game` type and
`provider::GameProvider` / `ProviderRegistry`. Steam network code stays in `steam.rs` and
`drops.rs`. To add another store, implement `GameProvider`, add a backend module next to the
Steam one, and fill the same `Game` fields; selection and UI code do not need changes.

### Achievements

- `achievements list <APP_ID>` reads the achievement schema and lock state. It changes nothing.
- `achievements unlock <APP_ID> --id NAME` shows a preview with the game name and exact
  achievements, then asks you to type `UNLOCK <app_id> <name1>,<name2>`. `--yes` skips the typed
  phrase for scripts. The live lock state is checked again before any change.
- Unlocks are sent in batches of 5 by default (limit 1 to 10). Steam errors report the game and
  exact achievements in the failed batch.
- Achievement changes are blocked by default for a conservative list of anti-cheat games:
  Team Fortress 2, Dota 2, Counter-Strike 2, Rust, Rainbow Six Siege, Helldivers 2, PUBG,
  Destiny 2, Apex Legends, Naraka: Bladepoint, Elden Ring and ARK: Survival Ascended.
- Achievement changes can be permanent. Use this only on your own account.

## Releases and install

Download packages from the [latest release](https://github.com/Axpredate/Steamhurst/releases/latest).
The release workflow runs on tags `v*` and builds these packages plus `SHA256SUMS`:

- `steamhurst-windows-x64-setup.exe` (Windows installer)
- `steamhurst-windows-x64.zip`
- `steamhurst-linux-x64.tar.gz`
- `steamhurst-linux-arm64.tar.gz`
- `steamhurst-linux-arm64.AppImage`

Each archive and the AppImage have the program, README, licence and security policy. The
AppImage opens the desktop app when started without arguments. With arguments it runs the
command-line program, for example `./steamhurst-linux-arm64.AppImage doctor --json`.
The workflow smoke-tests `doctor --json` for Linux x64 and Linux ARM64 (with QEMU), and unpacks
the ARM64 AppImage and runs `doctor --json` inside it. The Windows x64 smoke test runs in CI on
a Windows runner. A manual workflow run builds and tests the packages without publishing a
release.

Linux install steps for ARM64 devices, portable Linux runtimes and emulators:

```sh
sha256sum -c SHA256SUMS
tar -xzf steamhurst-linux-arm64.tar.gz
chmod +x steamhurst-linux-arm64/steamhurst
./steamhurst-linux-arm64/steamhurst doctor --json
```

Windows steps:

- For the installer, run `steamhurst-windows-x64-setup.exe`. It installs Steamhurst to
  `%LOCALAPPDATA%\Programs\Steamhurst` for the current user only (no administrator prompt), adds
  Start Menu and Desktop shortcuts, adds an uninstall entry in Settings > Apps, and opens the
  app when install finishes.
- A new version finds the older Steamhurst and replaces it in the same folder, so a PC keeps
  only one copy. It also removes an old copy in another folder. Close the app before you
  install: a running copy blocks the file replace, and the setup then asks to retry or stop.
- To find the app later: use the **Steamhurst** shortcut on the Desktop, or open the Start
  Menu and type `Steamhurst`.
- For the zip, unzip `steamhurst-windows-x64.zip` and double-click `steamhurst.exe` to open the
  desktop app.
- Sign in inside the window: press **Continue as ...** to use the account signed in to your
  Steam client (no QR code), or press **Show QR code** and scan it with the Steam mobile app.
  On Windows, the game list loads from the running Steam client. On other systems, add your
  Steam Web API key in **Settings** for the game list after a local sign-in.
- For commands, open Command Prompt or PowerShell in the
  `%LOCALAPPDATA%\Programs\Steamhurst` folder and run `.\steamhurst.exe doctor --json`,
  `.\steamhurst.exe login`, and so on.

ARM64 AppImage steps (needs a Linux desktop with X11 for the window):

```sh
chmod +x steamhurst-linux-arm64.AppImage
./steamhurst-linux-arm64.AppImage doctor --json
./steamhurst-linux-arm64.AppImage gui
```

Some app launchers can add an app from a GitHub release. Enter `Axpredate/Steamhurst` as the
repository, and the launcher can install the ARM64 AppImage from the newest release.

For a portable setup, point `STEAMHURST_DATA_DIR` and `STEAMHURST_CONFIG_DIR` at folders on
the portable drive.

## Shell completions

```sh
steamhurst completions bash
steamhurst completions zsh
steamhurst completions fish
steamhurst completions powershell
```

Write the output to your shell's completion folder.

## Cross builds

Linux ARM64 is for ARM64 devices, portable Linux runtimes and emulators:

```sh
rustup target add aarch64-unknown-linux-gnu
cargo build --release --target aarch64-unknown-linux-gnu
```

On Debian or Ubuntu, install the ARM64 linker first:

```sh
sudo apt-get install gcc-aarch64-linux-gnu
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
```

The CI workflow builds and attaches the Linux ARM64 binary as an artifact.

## Data and configuration folders

Steamhurst keeps local data separate from the source repository:

- Windows: `%LOCALAPPDATA%\Steamhurst` for data and `%APPDATA%\Steamhurst` for config
- Linux: `~/.local/share/steamhurst` and `~/.config/steamhurst` (`XDG` folders are respected)
- macOS: `~/Library/Application Support/Steamhurst`

Override them with `STEAMHURST_DATA_DIR` and `STEAMHURST_CONFIG_DIR`. Tests always use these
overrides so they never touch real user folders. `settings.json` lives in the config folder;
extracted art lives in `artwork` in the data folder. `STEAMHURST_STEAM_DIR` points at a Steam
folder for portable installs.

## Documentation

- [ROADMAP.md](ROADMAP.md) - milestones P0 to P6
- [ARCHITECTURE.md](ARCHITECTURE.md) - components, data flow and modules
- [SECURITY.md](SECURITY.md) - account, token and approval rules
- [TESTING_STRATEGY.md](TESTING_STRATEGY.md) - test layers and limits
- [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md) - accepted decisions
- [CHANGELOG.md](CHANGELOG.md) - delivered changes
- [CONTRIBUTING.md](CONTRIBUTING.md) - local workflow

## Licence

MIT. See [LICENSE](LICENSE). Steamhurst is an independent project.

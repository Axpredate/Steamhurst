# Steamhurst

A small cross-platform Steam library idler for PCs and Linux ARM64 devices, including
emulators. Steamhurst is written in Rust and runs as one command-line program on Windows x64,
Linux x64 and Linux ARM64. It is a standalone project and is not part of a wider platform or
ecosystem.

**Status:** P2, P3 and P4 packaging are implemented. Commands: `login`, `status`, `library`,
`logout`, `idle`, `achievements`, `completions` and `doctor`. Live account checks for idling and
achievements and the first tagged release are still pending. The repository stays private
until the owner marks the project complete. See [ROADMAP.md](ROADMAP.md).

> Steamhurst is not made, endorsed or supported by Valve. Automated Steam idling can conflict
> with Steam's rules and may put an account at risk. Use it only with your own account and at
> your own risk. Read [SECURITY.md](SECURITY.md) first.

## Requirements

- Rust stable 1.88 or newer (for building)
- A Steam account for login and library commands
- `doctor` works offline and needs no account

## Build and run

```sh
cargo build --release
cargo run -- doctor
cargo run -- doctor --json
cargo run -- --version
```

The binary is `target/release/steamhurst` (`steamhurst.exe` on Windows).

## Commands

```sh
steamhurst login                     # QR login (recommended); scans with the Steam mobile app
steamhurst login --no-keyring        # QR login, save token in an encrypted vault file
steamhurst login --password          # account name, password and Steam Guard
steamhurst status [--json]           # check the saved token with a live Steam connection
steamhurst library [--json]          # list owned games, sorted by name
steamhurst logout [--json]           # remove the saved session from this computer
steamhurst doctor [--json]           # check local folders; never contacts Steam

steamhurst idle start --app 440 --mode cards
steamhurst idle start --app 440 --app 570 --mode playtime --duration-minutes 120
steamhurst idle status [--json]      # read local state; no Steam connection
steamhurst idle stop [--json]        # ask a running session to stop cleanly
steamhurst idle history [--json]     # recent local idle records

steamhurst achievements list 440 [--json]
steamhurst achievements unlock 440 --id ACH_NAME [--id ACH_OTHER]

steamhurst completions bash          # print shell completions to stdout
```

`login` uses a QR code by default. Password login supports Steam Guard email codes, mobile
authenticator codes and mobile/email approval. The Steam password is never saved. Steamhurst
saves only a refresh token and an optional Steam Guard machine token.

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
- Card drop counts are not read from Steam yet; card mode uses time-based rotation.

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

The repository stays private until the owner marks the project complete. The release workflow
runs on tags `v*` and builds three packages plus `SHA256SUMS`:

- `steamhurst-windows-x64.zip`
- `steamhurst-linux-x64.tar.gz`
- `steamhurst-linux-arm64.tar.gz`

Each package has the binary, README, licence and security policy. The workflow smoke-tests
`doctor --json` for Linux x64 and Linux ARM64 (with QEMU). The Windows x64 smoke test runs in
CI on a Windows runner. A manual workflow run builds and tests the packages without
publishing a release. The first tagged release is not published yet.

Linux install steps for ARM64 devices, portable Linux runtimes and emulators:

```sh
sha256sum -c SHA256SUMS
tar -xzf steamhurst-linux-arm64.tar.gz
chmod +x steamhurst-linux-arm64/steamhurst
./steamhurst-linux-arm64/steamhurst doctor --json
```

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
overrides so they never touch real user folders.

## Documentation

- [ROADMAP.md](ROADMAP.md) - milestones P0 to P5
- [ARCHITECTURE.md](ARCHITECTURE.md) - components, data flow and modules
- [SECURITY.md](SECURITY.md) - account, token and approval rules
- [TESTING_STRATEGY.md](TESTING_STRATEGY.md) - test layers and limits
- [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md) - accepted decisions
- [CHANGELOG.md](CHANGELOG.md) - delivered changes
- [CONTRIBUTING.md](CONTRIBUTING.md) - local workflow

## Licence

MIT. See [LICENSE](LICENSE). Steamhurst is an independent project.

# Steamhurst

A small cross-platform Steam library idler for PCs and Linux ARM64 devices, including
emulators. Steamhurst is written in Rust and runs as one command-line program on Windows x64,
Linux x64 and Linux ARM64. It is a standalone project and is not part of a wider platform or
ecosystem.

**Status:** P1. Commands: `login`, `status`, `library`, `logout` and `doctor`. Card farming,
playtime idling and achievements are planned in [ROADMAP.md](ROADMAP.md) and are not
implemented yet.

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

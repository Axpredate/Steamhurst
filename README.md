# Steamhurst

A small cross-platform Steam library idler for PCs and Linux ARM64 devices, including
emulators. Steamhurst is written in Rust and runs as one command-line program on Windows x64,
Linux x64 and Linux ARM64.

**Status:** P0 foundation only. The current release has the `doctor` command. Steam login,
card farming, playtime and achievements are planned in [ROADMAP.md](ROADMAP.md) and are not
implemented yet.

> Steamhurst is not made, endorsed or supported by Valve. Automated Steam idling can conflict
> with Steam's rules and may put an account at risk. Use it only with your own account and at
> your own risk. Read [SECURITY.md](SECURITY.md) first.

## Requirements

- Rust stable 1.80 or newer (for building)
- No account password or API key is needed for `doctor`
- Network access only when future login and Steam commands are used; `doctor` works offline

## Build and run

```sh
cargo build --release
cargo run -- doctor
cargo run -- doctor --json
cargo run -- --version
```

The binary is `target/release/steamhurst` (`steamhurst.exe` on Windows).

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
- [ARCHITECTURE.md](ARCHITECTURE.md) - components, data flow and planned modules
- [SECURITY.md](SECURITY.md) - account, token and approval rules
- [TESTING_STRATEGY.md](TESTING_STRATEGY.md) - test layers and limits
- [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md) - accepted decisions
- [CHANGELOG.md](CHANGELOG.md) - delivered changes
- [CONTRIBUTING.md](CONTRIBUTING.md) - local workflow

## Licence

MIT. See [LICENSE](LICENSE). Steamhurst is an independent project.

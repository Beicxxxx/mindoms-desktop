# Mindoms

> Mindoms is an independent open-source project. It is not affiliated with, endorsed by or sponsored by Apple Inc. or Microsoft Corporation. macOS is a trademark of Apple Inc. Windows is a trademark of Microsoft Corporation.

**macOS-style desktop for Windows.**

[简体中文](README.zh-CN.md)

## Status

Early development. Nothing is usable yet. The workspace builds, and every component is a placeholder that logs one line and exits.

## Architecture

Mindoms is a multi-process shell. Each part of the desktop runs as its own process, so one crash does not take down the rest.

| Crate | Kind | Purpose |
|---|---|---|
| `mindoms-shell` | binary | Supervisor. Starts and watches the other processes. |
| `menubar` (`mindoms-menubar`) | binary | Menu bar at the top of the screen. |
| `dock` (`mindoms-dock`) | binary | Dock. |
| `desktop` (`mindoms-desktop`) | binary | Desktop surface: wallpaper and icons. |
| `ui` (`mindoms-ui`) | library | Direct2D / DirectComposition UI layer. |
| `i18n` (`mindoms-i18n`) | library | Localization with Fluent and ICU4X. Simplified Chinese and English from day one. |
| `common` (`mindoms-common`) | library | Shared settings, IPC and logging. |

The planned feature set is the behaviour inventory in [`docs/feature-inventory.zh.md`](docs/feature-inventory.zh.md) (Chinese).

## Building

Requirements:

- Windows 10 or 11, x86-64
- Rust stable with the `x86_64-pc-windows-msvc` target (installed automatically from `rust-toolchain.toml`)
- Visual Studio Build Tools with the "Desktop development with C++" workload (MSVC linker and Windows SDK)

```powershell
cargo build --workspace
cargo test --workspace
cargo run -p mindoms-shell
```

Set `MINDOMS_LOG=debug` for more log output.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Mindoms is free software, licensed under the GNU General Public License, version 3 or (at your option) any later version. See [LICENSE](LICENSE).

# Mindoms

> Mindoms is an independent open-source project. It is not affiliated with, endorsed by or sponsored by Apple Inc. or Microsoft Corporation. macOS is a trademark of Apple Inc. Windows is a trademark of Microsoft Corporation.

**macOS-style desktop for Windows.**

[简体中文](README.zh-CN.md)

## Status

Early development, milestone M1 (menu bar, Dock and tray replace the Windows taskbar). The code builds and passes its tests and lints on Windows in CI. It has not yet been run on a real Windows 11 machine, so treat it as untested.

What M1 contains:

- **Shell supervisor and watchdog**: start and restart the other processes, hide the Windows taskbar and give it back on exit or crash, keep maximized windows clear of the menu bar and Dock.
- **Menu bar**: the foreground app's menus, a system menu, clock, battery, input method and the system tray.
- **Dock**: pinned and running apps, minimized windows, Downloads and Trash, menus, drag to reorder, file drops, automatic and smart hiding.

Keys while Mindoms runs:

| Keys | Action |
|---|---|
| Ctrl+Alt+Shift+F12 | Quit Mindoms and restore the Windows taskbar |
| Ctrl+Alt+Shift+F11 | Emergency restore, handled by the watchdog even if the shell hangs |

## Architecture

Mindoms is a multi-process shell. Each part of the desktop runs as its own process, so one crash does not take down the rest.

| Crate | Kind | Purpose |
|---|---|---|
| `mindoms-shell` | binary | Supervisor and watchdog. Starts and watches the other processes, owns the taskbar and work area. |
| `menubar` (`mindoms-menubar`) | binary | Menu bar at the top of the screen, and the system tray host. |
| `dock` (`mindoms-dock`) | binary | Dock. |
| `desktop` (`mindoms-desktop`) | binary | Desktop surface (later milestone; placeholder). |
| `ui` (`mindoms-ui`) | library | Glass material (Windows.UI.Composition), Direct2D drawing, DirectWrite fonts, pop-up menus. |
| `i18n` (`mindoms-i18n`) | library | Localization with Fluent and ICU4X. Simplified Chinese and English from day one. |
| `common` (`mindoms-common`) | library | Windows-specific shared code: settings, IPC, heartbeat, app windows, protected folders, logging. |
| `core` (`mindoms-core`) | library | Platform-independent logic from the behaviour specs, unit-tested on any OS. |

The planned feature set is the behaviour inventory in [`docs/feature-inventory.zh.md`](docs/feature-inventory.zh.md) (Chinese). Design values and their sources are listed in [`docs/design-tokens.zh.md`](docs/design-tokens.zh.md). Third-party assets and their licences are listed in [`ASSETS.md`](ASSETS.md).

## Fonts

Mindoms draws Latin text with Inter and Chinese text with vivo Sans, falling back to Microsoft YaHei UI and then the system. Neither font is stored in this repository. The installer puts them in a `fonts` folder next to the executables; without them Mindoms uses the fallbacks.

## Building

Requirements:

- Windows 11, x86-64 (M1 supports Windows 11 only)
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

# Assets

Every asset Mindoms ships or loads, with its licence. The rule: no asset whose licence does not allow it. Apple's assets are judged one by one by their licence; the ones checked so far (SF fonts, SF Symbols, Apple design kits, macOS wallpapers, sounds, cursors and icons) may not be used, because the macOS licence agreement limits them to Apple-branded systems.

## Fonts

| Asset | Licence | In this repository | How it reaches users |
|---|---|---|---|
| Inter (variable) | SIL Open Font License 1.1 | No | Installer copies it to `fonts\` next to the executables |
| vivo Sans (variable) | vivo Sans font licence: may be distributed with an app, not alone; no modification (no subsetting); the app must credit it and include the licence; revocable | No | Installer copies the unmodified files and the licence to `fonts\` |
| Microsoft YaHei UI | Part of Windows | No | Used from the system as a fallback, never copied |

The in-app credit is in the menu bar's system menu, About Mindoms. It names both fonts and opens the `fonts\` folder. The installer puts each font's licence in `fonts\licenses\<font>\` (the vivo Sans licence requires shipping it with the app) and the SHA-256 of every font file in `fonts\SHA256SUMS.txt`.

Packaging (`ci/fetch-fonts.ps1`, CI job "Installer"): Inter is pinned to release 4.1 and checked against its SHA-256. vivo Sans has no stable official download link, so its archive URL and SHA-256 come from the repository variables `VIVO_SANS_URL` and `VIVO_SANS_SHA256`. Set them only after downloading the official archive and reading its licence. Font files are copied unchanged. Release builds (tags `v*`, manual runs) fail when vivo Sans is missing; other builds warn and fall back to Microsoft YaHei.

## Build tools in the installer

| Tool | Licence | Note |
|---|---|---|
| Inno Setup | Inno Setup License (free, allows commercial and open-source use) | Builds `Mindoms-<version>-x64-setup.exe`; its setup stub runs only during install |

## Icons and glyphs

| Asset | Source | Licence |
|---|---|---|
| Menu bar logo, status glyphs (Control Center, search, battery, chevron) | Drawn in code by Mindoms (`crates/menubar/src/status.rs`) | GPL-3.0-or-later |
| Dock launcher glyph | Drawn in code by Mindoms (`crates/dock/src/dock.rs`) | GPL-3.0-or-later |
| App, folder, Downloads and Trash icons in the Dock | Read from the Windows shell at run time | Not distributed by Mindoms |
| Tray icons | Provided by each app at run time | Not distributed by Mindoms |

## Sounds, cursors, wallpapers

None yet. The Dock's removal "poof" animation (DK-30) is drawn in code (crates/core/src/dock/poof.rs), with no image asset. The poof sound and the Trash sound (DK-25) need original recordings; they are not started.

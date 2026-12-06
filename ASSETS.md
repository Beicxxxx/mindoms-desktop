# Assets

Every asset Mindoms ships or loads, with its licence. The rule: no asset whose licence does not allow it. Apple's assets are judged one by one by their licence; the ones checked so far (SF fonts, SF Symbols, Apple design kits, macOS wallpapers, sounds, cursors and icons) may not be used, because the macOS licence agreement limits them to Apple-branded systems.

## Fonts

| Asset | Licence | In this repository | How it reaches users |
|---|---|---|---|
| Inter (variable) | SIL Open Font License 1.1 | No | Installer copies it to `fonts\` next to the executables |
| vivo Sans (variable) | vivo Sans font licence: may be distributed with an app, not alone; no modification (no subsetting); the app must credit it and include the licence; revocable | No | Installer copies the unmodified files and the licence to `fonts\` |
| Microsoft YaHei UI | Part of Windows | No | Used from the system as a fallback, never copied |

Open item: the in-app credit for vivo Sans (licence requirement) is not started. It must be in place before any release that ships the font.

## Icons and glyphs

| Asset | Source | Licence |
|---|---|---|
| Menu bar logo, status glyphs (Control Center, search, battery, chevron) | Drawn in code by Mindoms (`crates/menubar/src/status.rs`) | GPL-3.0-or-later |
| Dock launcher glyph | Drawn in code by Mindoms (`crates/dock/src/dock.rs`) | GPL-3.0-or-later |
| App, folder, Downloads and Trash icons in the Dock | Read from the Windows shell at run time | Not distributed by Mindoms |
| Tray icons | Provided by each app at run time | Not distributed by Mindoms |

## Sounds, cursors, wallpapers

None yet. The Dock's "poof" sound and animation (DK-30) and the Trash sound (DK-25) need original assets; they are not started.

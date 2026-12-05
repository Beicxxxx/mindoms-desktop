# Contributing to Mindoms

Thank you for helping. Mindoms is licensed under GPL-3.0-or-later. By sending a contribution you agree that it is released under the same license.

## Clean-room rule

Mindoms is an independent implementation. Write all code, text and artwork yourself.

- Do not copy code, text, images or other files from other macOS-style shells or from software whose license does not allow it.
- The behaviour descriptions in [`docs/feature-inventory.zh.md`](docs/feature-inventory.zh.md) are the requirements. Implement from those descriptions, not from another project's source.

## No Apple assets

The repository must not contain any Apple Inc. assets. This includes:

- icons, cursors and glyphs
- fonts (for example San Francisco, New York, PingFang)
- wallpapers and other images
- sounds
- Apple logos and trademarks used as artwork

All artwork in Mindoms must be original or under a license compatible with GPL-3.0-or-later, with the source and license recorded next to the file. Pull requests that add Apple assets will be closed.

## Before you open a pull request

Run these commands on Windows and make sure all of them pass:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace
cargo test --workspace
```

## Localization

Every user-visible string goes through `mindoms-i18n`. When you add a message, add it to both `crates/i18n/locales/zh-CN/` and `crates/i18n/locales/en-US/`. A test fails if the two locales have different message IDs.

---

# 参与贡献（简体中文摘要）

- Mindoms 采用 GPL-3.0-or-later 许可证。提交贡献即表示你同意按该许可证发布。
- 本项目是独立实现。不得从其他 macOS 风格桌面外壳或许可证不允许的软件中复制代码、文字或图片。以 `docs/feature-inventory.zh.md` 中的行为描述为需求来源。
- 仓库中不得包含任何 Apple 素材，包括图标、字体、壁纸、声音和标志。
- 新增界面文字时，必须同时添加到 `zh-CN` 和 `en-US` 两个目录。
- 提交拉取请求前，必须在 Windows 上通过上面四条命令。

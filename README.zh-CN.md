# Mindoms

> Mindoms 是独立的开源项目，与 Apple Inc. 和 Microsoft Corporation 无关联，未获其认可或赞助。macOS 是 Apple Inc. 的商标。Windows 是 Microsoft Corporation 的商标。

**适用于 Windows 的 macOS 风格桌面。**

[English](README.md)

## 状态

早期开发阶段，目前还不能使用。工作区可以构建。每个组件目前都是占位程序：输出一行日志后退出。

## 架构

Mindoms 是多进程桌面外壳。桌面的每个部分在独立进程中运行，一个部分崩溃不会影响其他部分。

| Crate | 类型 | 用途 |
|---|---|---|
| `mindoms-shell` | 可执行程序 | 监管进程，启动并监视其他进程。 |
| `menubar`（`mindoms-menubar`） | 可执行程序 | 屏幕顶部的菜单栏。 |
| `dock`（`mindoms-dock`） | 可执行程序 | 程序坞（Dock）。 |
| `desktop`（`mindoms-desktop`） | 可执行程序 | 桌面：壁纸与图标。 |
| `ui`（`mindoms-ui`） | 库 | Direct2D / DirectComposition 界面层。 |
| `i18n`（`mindoms-i18n`） | 库 | 基于 Fluent 和 ICU4X 的本地化。从第一天起支持简体中文和英文。 |
| `common`（`mindoms-common`） | 库 | 共享的设置、进程间通信和日志。 |

计划实现的功能见行为清单 [`docs/feature-inventory.zh.md`](docs/feature-inventory.zh.md)。

## 构建

环境要求：

- Windows 10 或 11，x86-64
- Rust stable 与 `x86_64-pc-windows-msvc` 目标（由 `rust-toolchain.toml` 自动安装）
- Visual Studio Build Tools，并安装「使用 C++ 的桌面开发」工作负载（提供 MSVC 链接器和 Windows SDK）

```powershell
cargo build --workspace
cargo test --workspace
cargo run -p mindoms-shell
```

设置 `MINDOMS_LOG=debug` 可以输出更多日志。

## 参与贡献

见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 许可证

Mindoms 是自由软件，按 GNU 通用公共许可证第 3 版或（由你选择）任何更新版本授权。见 [LICENSE](LICENSE)。

# Mindoms

> Mindoms 是独立的开源项目，与 Apple Inc. 和 Microsoft Corporation 无关联，未获其认可或赞助。macOS 是 Apple Inc. 的商标。Windows 是 Microsoft Corporation 的商标。

**适用于 Windows 的 macOS 风格桌面。**

[English](README.md)

## 状态

早期开发，里程碑 M1（用菜单栏、程序坞和托盘代替 Windows 任务栏）。代码在 CI 的 Windows 环境里能构建，测试和代码检查都通过。还没有在真实的 Windows 11 电脑上运行过，请当作未验证。

M1 包含：

- **外壳监管进程和看门狗**：启动并在需要时重启其他进程；隐藏 Windows 任务栏，退出或崩溃时还原；让最大化窗口避开菜单栏和程序坞。
- **菜单栏**：前台应用的菜单、系统菜单、时钟、电池、输入法和系统托盘。
- **程序坞**：固定和运行中的应用、最小化窗口、下载和废纸篓、右键菜单、拖动排序、拖放文件、自动隐藏和智能隐藏。

运行时的快捷键：

| 按键 | 作用 |
|---|---|
| Ctrl+Alt+Shift+F12 | 退出 Mindoms，还原 Windows 任务栏 |
| Ctrl+Alt+Shift+F11 | 紧急还原，外壳卡死时由看门狗处理 |

## 架构

Mindoms 是多进程外壳。桌面的每个部分都是单独的进程，一个崩溃不会拖垮其他部分。

| Crate | 类型 | 用途 |
|---|---|---|
| `mindoms-shell` | 可执行 | 监管进程和看门狗。启动并监视其他进程，管理任务栏和工作区。 |
| `menubar`（`mindoms-menubar`） | 可执行 | 屏幕顶部的菜单栏，以及系统托盘宿主。 |
| `dock`（`mindoms-dock`） | 可执行 | 程序坞。 |
| `desktop`（`mindoms-desktop`） | 可执行 | 桌面（后续里程碑；目前是占位程序）。 |
| `ui`（`mindoms-ui`） | 库 | 玻璃材质（Windows.UI.Composition）、Direct2D 绘制、DirectWrite 字体、弹出菜单。 |
| `i18n`（`mindoms-i18n`） | 库 | 基于 Fluent 和 ICU4X 的本地化。简体中文和英文从第一天起支持。 |
| `common`（`mindoms-common`） | 库 | Windows 相关的共享代码：设置、进程间通信、心跳、应用窗口、受保护文件夹、日志。 |
| `core`（`mindoms-core`） | 库 | 来自行为规格、与平台无关的逻辑，可在任何系统上做单元测试。 |

计划功能见行为清单 [`docs/feature-inventory.zh.md`](docs/feature-inventory.zh.md)。设计数值及其来源见 [`docs/design-tokens.zh.md`](docs/design-tokens.zh.md)。第三方素材及许可证见 [`ASSETS.md`](ASSETS.md)。

## 字体

拉丁字母和数字用 Inter，中文用 vivo Sans，再回退到微软雅黑 UI 和系统字体。两种字体都不放在本仓库里。安装包把它们放到程序旁边的 `fonts` 文件夹；没有它们时 Mindoms 使用回退字体。

## 构建

环境要求：

- Windows 11，x86-64（M1 只支持 Windows 11）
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

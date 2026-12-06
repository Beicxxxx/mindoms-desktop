# 设计令牌

代码里的每个视觉数值都来自 `crates/core/src/tokens.rs`，每个值都记录来源。本文件列出全部令牌；`mindoms-core` 的测试检查本文件没有漏掉任何令牌。

## 来源等级

用户没有 Mac，所以数值只用公开来源，按以下优先级：

1. **有文档**：苹果《人机界面指南》（HIG）正文写明的数值。
2. **已测量**：在苹果官方截图（apple.com、新闻稿、WWDC）上逐像素测量。
3. **二手来源**：可靠评测或社区测量，或 Mindoms 行为规格里定的数值。
4. **估计值**：还没有公开来源。M1 验收前必须测量。

苹果的 Figma/Sketch 设计套件不能用：它们的许可证禁止用于非苹果平台的软件。

## 令牌

| 名称 | 值 | 单位 | 等级 | 来源 |
|---|---|---|---|---|
| `menubar.height` | 24.0 | pt | 有文档 | Apple HIG, The menu bar: "The menu bar's height is 24 pt." https://developer.apple.com/design/human-interface-guidelines/the-menu-bar |
| `menubar.font_size` | 13.0 | pt | 有文档 | Apple HIG, Typography, macOS built-in text styles table https://developer.apple.com/design/human-interface-guidelines/typography |
| `menubar.left_margin` | 8.0 | pt | 二手来源 | Mindoms spec docs/specs/04-menubar.md (MB-02) |
| `menubar.logo_width` | 34.0 | pt | 二手来源 | Mindoms spec docs/specs/04-menubar.md (MB-02) |
| `menubar.title_padding` | 20.0 | pt | 二手来源 | Mindoms spec docs/specs/04-menubar.md (MB-02) |
| `menubar.right_margin` | 10.0 | pt | 二手来源 | Mindoms spec docs/specs/04-menubar.md (MB-02) |
| `menubar.status_item_padding` | 9.0 | pt | 二手来源 | Mindoms spec docs/specs/04-menubar.md (MB-02) |
| `menubar.status_icon_size` | 16.0 | pt | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `menubar.title_highlight_radius` | 5.0 | pt | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `text.body.size` | 13.0 | pt | 有文档 | Apple HIG, Typography, macOS built-in text styles table https://developer.apple.com/design/human-interface-guidelines/typography |
| `text.body.line_height` | 16.0 | pt | 有文档 | Apple HIG, Typography, macOS built-in text styles table https://developer.apple.com/design/human-interface-guidelines/typography |
| `text.callout.size` | 12.0 | pt | 有文档 | Apple HIG, Typography, macOS built-in text styles table https://developer.apple.com/design/human-interface-guidelines/typography |
| `text.subheadline.size` | 11.0 | pt | 有文档 | Apple HIG, Typography, macOS built-in text styles table https://developer.apple.com/design/human-interface-guidelines/typography |
| `text.minimum.size` | 10.0 | pt | 有文档 | Apple HIG, Typography, macOS built-in text styles table https://developer.apple.com/design/human-interface-guidelines/typography |
| `menu.item_height` | 22.0 | pt | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `menu.corner_radius` | 12.0 | pt | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `menu.padding` | 5.0 | pt | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `menu.selection_radius` | 6.0 | pt | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `window.corner_radius` | 16.0 | pt | 估计值 | Reports differ: 16 pt (github.com/hinrichb/corners README) vs 20 pt (gamery.app/blog/liquid-glass); measure on official screenshots |
| `dock.icon_size` | 48.0 | pt | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `dock.magnified_size` | 128.0 | pt | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `dock.padding_ratio` | 0.175 | × icon | 二手来源 | Community measurement of macOS 27 Dock screenshots, GNOMAC issue #10 https://github.com/Nayzer974/GNOMAC/issues/10 (secondary; verify against apple.com screenshots) |
| `dock.corner_ratio` | 0.39 | × dock thickness | 二手来源 | Community measurement of macOS 27 Dock screenshots, GNOMAC issue #10 https://github.com/Nayzer974/GNOMAC/issues/10 (secondary; verify against apple.com screenshots) |
| `dock.separator_ratio` | 0.36 | × icon | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `dock.indicator_size` | 4.0 | pt | 二手来源 | Community measurement of macOS 27 Dock screenshots, GNOMAC issue #10 https://github.com/Nayzer974/GNOMAC/issues/10 (secondary; verify against apple.com screenshots) |
| `dock.indicator_offset` | 3.0 | pt | 二手来源 | Community measurement of macOS 27 Dock screenshots, GNOMAC issue #10 https://github.com/Nayzer974/GNOMAC/issues/10 (secondary; verify against apple.com screenshots) |
| `dock.indicator_opacity` | 0.55 |  | 二手来源 | Community measurement of macOS 27 Dock screenshots, GNOMAC issue #10 https://github.com/Nayzer974/GNOMAC/issues/10 (secondary; verify against apple.com screenshots) |
| `dock.magnify_radius` | 3.0 | slots | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `dock.label_max_width` | 250.0 | pt | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `dock.icon_content_ratio` | 0.805 | × slot | 二手来源 | macOS app icon body 824×824 centred on a 1024×1024 canvas (100 px gutter), Apple Developer Forums thread 670578 https://developer.apple.com/forums/thread/670578. Windows icons fill their square, so the Dock draws them at 824/1024 of the slot to match the visual density of macOS icons |
| `dock.menu_gap` | 8.0 | pt | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `glass.opacity_default` | 0.5 | 0–1 | 二手来源 | 9to5Mac, macOS 27 Golden Gate: Liquid Glass slider from transparent to opaque; M1 plan §4.1 puts the default in the middle https://9to5mac.com/2026/09/14/macos-27-golden-gate-now-available-here-is-everything-new/ |
| `glass.clear_dimming` | 0.35 | opacity | 有文档 | Apple HIG, Materials: clear Liquid Glass over bright content, dark dimming layer of 35% opacity https://developer.apple.com/design/human-interface-guidelines/materials |
| `glass.blur_std_dev` | 30.0 | px | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `glass.saturation` | 1.8 | × | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `glass.tint_light_alpha` | 0.25 | opacity | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `glass.tint_dark_alpha` | 0.35 | opacity | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `glass.edge_highlight_alpha` | 0.35 | opacity | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |
| `motion.dock_autohide` | 320.0 | ms | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `motion.dock_magnify_settle` | 150.0 | ms | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `motion.dock_bounce_hop` | 620.0 | ms | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `motion.dock_item_in_out` | 300.0 | ms | 二手来源 | Mindoms spec docs/specs/05-dock.md |
| `motion.dock_poof` | 400.0 | ms | 估计值 | No public source; screenshots cannot show timing. Measure frame by frame from an official macOS 27 demo video |
| `motion.menu_fade_out` | 150.0 | ms | 估计值 | No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance |

颜色令牌（系统强调色、标签色）在同一文件的 `color` 模块里，来源是 HIG「Color」页的系统颜色表；标签色是估计值。

## 待测量（估计值）

以下 15 个令牌是估计值，M1 验收前要在官方 macOS 27 截图（时长类用官方演示视频逐帧）上测量并更新：

- `menubar.status_icon_size`
- `menubar.title_highlight_radius`
- `menu.item_height`
- `menu.corner_radius`
- `menu.padding`
- `menu.selection_radius`
- `window.corner_radius`
- `dock.separator_ratio`
- `glass.blur_std_dev`
- `glass.saturation`
- `glass.tint_light_alpha`
- `glass.tint_dark_alpha`
- `glass.edge_highlight_alpha`
- `motion.dock_poof`
- `motion.menu_fade_out`

测量方法：取 apple.com 或新闻稿里 100% 缩放的 macOS 27 截图，量出像素值后按截图缩放比（Retina 为 2）换算成 pt。记下截图链接，把等级改为「已测量」。

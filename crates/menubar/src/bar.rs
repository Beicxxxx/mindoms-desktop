//! The menu bar window on the primary monitor (MB-01 to MB-03, MB-16, MB-24, MB-40, MB-41).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use fluent_bundle::FluentArgs;
use mindoms_common::ipc::{self, SHELL_CLASS};
use mindoms_common::msgloop;
use mindoms_common::win::{hwnd_from_id, now_ms};
use mindoms_common::windows_info::{title, window_rect};
use mindoms_common::{apps, paths};
use mindoms_core::apps::identity::AppId;
use mindoms_core::clock::ClockLocale;
use mindoms_core::geometry::{pt_to_px, Edge, Rect};
use mindoms_core::ipc::Message;
use mindoms_core::menu::{Keys, MenuItem};
use mindoms_core::menubar::{
    layout, Layout, LayoutInput, LayoutMetrics, MenuTracker, Signature, TitleAction,
};
use mindoms_core::settings::{MenuBarBackground, Settings};
use mindoms_core::tokens;
use mindoms_core::tray::{display_name, IconKey, TrayIcon};
use mindoms_i18n::{Localizer, SupportedLocale};
use mindoms_ui::glass::GlassParams;
use mindoms_ui::paint::{self, Color, RectF};
use mindoms_ui::{theme, window, Graphics, Layer, TextStyle, Weight};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, SetWindowPos,
    ShowWindow, HWND_TOPMOST, MONITORINFOF_PRIMARY, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_DPICHANGED, WM_INPUTLANGCHANGEREQUEST, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
    WM_RBUTTONDOWN,
};

use crate::actions::{self, Action, ConfirmTexts, Sys};
use crate::appmenu::{self, ForegroundApp, GenericTitle, MenuSource};
use crate::status::{self, Status};
use crate::tray_host;
use crate::STEM;
use mindoms_ui::popup::{self, Align, Entry};

const BAR_CLASS: &str = "Mindoms.MenuBar.Bar";
/// Icon bitmap cache limit (MB-24).
const ICON_CACHE_MAX: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
struct MonitorInfo {
    device: String,
    rect: Rect,
    dpi: u32,
}

struct Bar {
    hwnd: HWND,
    layer: Layer,
    mon: MonitorInfo,
    layout: Layout,
    /// Status items in layout order (right to left).
    status: Vec<Status>,
    /// Tray icons placed in the bar, in layout order.
    tray: Vec<IconKey>,
    full_screen: bool,
    signature: Signature,
}

/// What a click hit.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Hit {
    /// Index into the menu slots: 0 = logo, 1 = app name, 2.. = titles.
    Menu(usize),
    Status(Status, i32),
    Tray(IconKey, i32),
    Overflow(i32),
}

pub struct App {
    g: Graphics,
    l10n: Localizer,
    settings: Settings,
    metrics: LayoutMetrics,
    bars: Vec<Bar>,
    fg: Option<ForegroundApp>,
    dark: bool,
    tray: Vec<TrayIcon>,
    icons: HashMap<(u64, bool, i32), ID2D1Bitmap1>,
    tracker: MenuTracker,
    full_screen: HashSet<String>,
    last_tick_ms: u64,
    open_slot: Option<(usize, usize)>,
    /// MB-03: text colour chosen from the wallpaper while the bar has no background.
    wall_dark_text: Option<bool>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` with the app state unless it is borrowed further up the stack.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

fn clock_locale(l: SupportedLocale) -> ClockLocale {
    match l {
        SupportedLocale::ZhCn => ClockLocale::ZhCn,
        SupportedLocale::EnUs => ClockLocale::EnUs,
    }
}

// ---- Monitors ----------------------------------------------------------------------------

unsafe extern "system" fn mon_cb(
    m: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> windows::core::BOOL {
    // SAFETY: `data` is the Vec below, alive during the enumeration.
    let out = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: cbSize announces the extended struct.
    if unsafe { GetMonitorInfoW(m, &mut info.monitorInfo as *mut MONITORINFO) }.as_bool()
        && info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0
    {
        let (mut dx, mut dy) = (96, 96);
        // SAFETY: valid out pointers.
        let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        let r = info.monitorInfo.rcMonitor;
        out.push(MonitorInfo {
            device: mindoms_common::win::from_wide(&info.szDevice),
            rect: Rect::new(r.left, r.top, r.right, r.bottom),
            dpi: dx.max(96),
        });
    }
    windows::core::BOOL(1)
}

/// M1 decision 4: the menu bar lives on the primary monitor only.
fn monitors() -> Vec<MonitorInfo> {
    let mut v: Vec<MonitorInfo> = Vec::new();
    // SAFETY: callback only touches `v`.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(mon_cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

// ---- Window procedure ---------------------------------------------------------------------

unsafe extern "system" fn bar_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => window::mouse_activate(),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let x = (l.0 & 0xFFFF) as i16 as i32;
            on_click(h, x, m == WM_RBUTTONDOWN);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            with(|a| a.sync_monitors());
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { msgloop::default_proc(h, m, w, l) },
    }
}

// ---- App ---------------------------------------------------------------------------------

impl App {
    fn text_color(&self) -> Color {
        let c = tokens::color::LABEL;
        Color::from_rgb(if self.dark { c.dark } else { c.light }, 0.92)
    }

    fn glass(&self) -> Option<GlassParams> {
        (self.settings.menubar.background == MenuBarBackground::Glass)
            .then(|| GlassParams::for_theme(self.dark, self.settings.general.glass_opacity))
    }

    fn bar_height_px(&self, dpi: u32) -> i32 {
        pt_to_px(tokens::MENU_BAR_HEIGHT.value, dpi)
    }

    fn reserve(&self, bar: &Bar) {
        let msg = Message::Reserve {
            component: STEM.into(),
            monitor: bar.mon.device.clone(),
            edge: Edge::Top,
            px: self.bar_height_px(bar.mon.dpi),
        };
        ipc::send(SHELL_CLASS, &msg, 500);
    }

    fn create_bar(&self, mon: MonitorInfo) -> Result<Bar> {
        let h = self.bar_height_px(mon.dpi);
        let hwnd = window::create_shell_window(
            BAR_CLASS,
            mon.rect.left,
            mon.rect.top,
            mon.rect.width(),
            h,
        )?;
        let mut layer = Layer::new(&self.g, hwnd)?;
        layer.scale = mon.dpi as f32 / 96.0;
        layer.resize(mon.rect.width(), h)?;
        layer.set_glass(&self.g, self.glass(), 0.0)?;
        // SAFETY: show without activating.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                mon.rect.left,
                mon.rect.top,
                mon.rect.width(),
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        Ok(Bar {
            hwnd,
            layer,
            mon,
            layout: Layout::default(),
            status: Vec::new(),
            tray: Vec::new(),
            full_screen: false,
            signature: Signature::default(),
        })
    }

    /// MB-01: one bar per monitor; destroy extra, create missing.
    pub fn sync_monitors(&mut self) {
        let mons = monitors();
        self.bars.retain(|b| {
            let keep = mons.contains(&b.mon);
            if !keep {
                // SAFETY: our own window.
                unsafe {
                    let _ = DestroyWindow(b.hwnd);
                }
            }
            keep
        });
        for m in mons {
            if !self.bars.iter().any(|b| b.mon == m) {
                match self.create_bar(m) {
                    Ok(b) => {
                        self.reserve(&b);
                        self.bars.push(b);
                    }
                    Err(e) => tracing::error!("cannot create a menu bar: {e}"),
                }
            }
        }
        crate::wallpaper::request(self.wallpaper_ask());
        self.redraw(true);
    }

    pub fn reload_settings(&mut self) -> Option<()> {
        self.settings = mindoms_common::settings::load(&paths::settings_file());
        self.theme_changed();
        Some(())
    }

    /// What the wallpaper worker should measure: the primary bar's monitor, only while the
    /// bar has no background (MB-03).
    fn wallpaper_ask(&self) -> Option<crate::wallpaper::Ask> {
        if self.settings.menubar.background != MenuBarBackground::None {
            return None;
        }
        let b = self.bars.first()?;
        Some(crate::wallpaper::Ask {
            monitor: b.mon.rect,
            strip_px: self.bar_height_px(b.mon.dpi).max(1) as u32,
        })
    }

    /// Light or dark drawing: from the wallpaper when the bar has no background, otherwise
    /// from the system theme (MB-03).
    fn compute_dark(&mut self) -> bool {
        if self.settings.menubar.background == MenuBarBackground::None {
            if let Some(b) = crate::wallpaper::brightness() {
                let t = mindoms_core::wallpaper::dark_text(b, self.wall_dark_text);
                self.wall_dark_text = Some(t);
                return !t;
            }
        } else {
            self.wall_dark_text = None;
        }
        theme::is_dark(self.settings.general.appearance)
    }

    /// The wallpaper worker measured a new brightness.
    pub fn wallpaper_changed(&mut self) -> Option<()> {
        let dark = self.compute_dark();
        if dark != self.dark {
            self.dark = dark;
            self.redraw(true);
        }
        Some(())
    }

    pub fn theme_changed(&mut self) -> Option<()> {
        // The wallpaper may have changed too (WM_SETTINGCHANGE); measure again.
        crate::wallpaper::request(self.wallpaper_ask());
        let dark = self.compute_dark();
        self.dark = dark;
        let glass = self.glass();
        for b in &self.bars {
            if let Err(e) = b.layer.set_glass(&self.g, glass, 0.0) {
                tracing::warn!("cannot apply glass: {e}");
            }
        }
        self.redraw(true);
        Some(())
    }

    pub fn set_full_screen(&mut self, monitor: &str, on: bool) -> Option<()> {
        if on {
            self.full_screen.insert(monitor.to_owned());
        } else {
            self.full_screen.remove(monitor);
        }
        for b in &mut self.bars {
            let fs = self.full_screen.contains(&b.mon.device);
            if fs != b.full_screen {
                b.full_screen = fs;
                // SAFETY: show/hide without activation (TBW-20, MB-40).
                unsafe {
                    let _ = ShowWindow(b.hwnd, if fs { SW_HIDE } else { SW_SHOWNOACTIVATE });
                }
                if !fs {
                    window::raise_topmost(b.hwnd);
                }
            }
        }
        Some(())
    }

    pub fn tray_changed(&mut self) -> Option<()> {
        self.tray = tray_host::icons();
        let live: HashSet<u64> = self.tray.iter().filter_map(|i| i.icon_copy).collect();
        self.icons.retain(|(h, _, _), _| live.contains(h));
        self.redraw(false);
        Some(())
    }

    /// Once a second (and after every message batch): foreground app, clock, status (MB-41).
    pub fn tick(&mut self) {
        let now = now_ms();
        if now.saturating_sub(self.last_tick_ms) < 1000 {
            return;
        }
        self.last_tick_ms = now;
        let l10n = &self.l10n;
        let fm = l10n.format("file-manager", None);
        let titler = |t: GenericTitle| match t {
            GenericTitle::Table(m) => l10n.format(m.title_id, None),
            GenericTitle::Window => l10n.format("menu-window", None),
            GenericTitle::Help => l10n.format("menu-help", None),
        };
        if self.tracker.open_index().is_none() {
            if let Some(fg) = appmenu::read_foreground(&fm, titler) {
                self.fg = Some(fg);
            }
        }
        self.redraw(false);
    }

    fn statuses(&self) -> Vec<Status> {
        let opts = status::clock_options(&self.settings);
        let mut v = vec![
            Status::Clock(status::clock_text(clock_locale(self.l10n.locale()), &opts)),
            Status::ControlCenter,
            Status::Search,
        ];
        if self.settings.menubar.show_input_method {
            v.push(Status::Input(status::input_label()));
        }
        let probe = crate::probe::snapshot();
        if self.settings.menubar.show_wifi {
            match probe.wifi {
                crate::probe::Wifi::Hidden => {}
                crate::probe::Wifi::Disconnected => v.push(Status::Wifi {
                    bars: 0,
                    connected: false,
                }),
                crate::probe::Wifi::Connected { bars, .. } => v.push(Status::Wifi {
                    bars,
                    connected: true,
                }),
            }
        }
        if self.settings.menubar.show_battery {
            if let Some((percent, charging)) = status::battery() {
                v.push(Status::Battery { percent, charging });
            }
        }
        if self.settings.menubar.show_sound {
            if let Some(snd) = probe.sound {
                v.push(Status::Sound {
                    percent: snd.percent,
                    muted: snd.muted,
                    headphones: snd.headphones,
                });
            }
        }
        if self.settings.menubar.show_bluetooth && probe.bluetooth {
            v.push(Status::Bluetooth);
        }
        v
    }

    fn tray_in_bar(&self) -> (Vec<&TrayIcon>, bool) {
        let mut shown = Vec::new();
        let mut hidden = false;
        for i in &self.tray {
            let exe = tray_host::program_path(i);
            if self.settings.tray.in_menu_bar(&exe, &i.key.pref_id()) {
                shown.push(i);
            } else {
                hidden = true;
            }
        }
        (shown, hidden)
    }

    fn redraw(&mut self, force: bool) {
        let statuses = self.statuses();
        let (tray, has_hidden) = self.tray_in_bar();
        let tray_keys: Vec<IconKey> = tray.iter().map(|i| i.key).collect();
        let tray_sig: Vec<(String, bool)> = tray
            .iter()
            .map(|i| (format!("{:?}{:?}", i.key, i.icon_copy), false))
            .collect();
        let font = tokens::MENU_BAR_FONT_SIZE.value;
        let name_style = TextStyle {
            size: font,
            weight: Weight::Bold,
        };
        let title_style = TextStyle {
            size: font,
            weight: Weight::Regular,
        };
        let (app_name, titles) = match &self.fg {
            Some(f) => (f.name.clone(), f.titles.clone()),
            None => (String::new(), Vec::new()),
        };
        let icon_pt = tokens::MENU_BAR_STATUS_ICON.value;
        let open = self.open_slot;
        let dark = self.dark;
        for bi in 0..self.bars.len() {
            let bar = &self.bars[bi];
            let dpi = bar.mon.dpi;
            let scale = dpi as f32 / 96.0;
            let px = |dip: f32| (dip * scale).round() as i32;
            let status_widths: Vec<i32> = statuses
                .iter()
                .map(|s| match s {
                    Status::Clock(t) => px(self.g.fonts.text_width(t, title_style)),
                    Status::Input(t) => {
                        px(self.g.fonts.text_width(t, title_style).max(icon_pt * 0.8) + 8.0)
                    }
                    Status::Battery { .. } => px(icon_pt * 1.6),
                    Status::Wifi { .. } | Status::Sound { .. } => px(icon_pt * 1.1),
                    _ => px(icon_pt),
                })
                .collect();
            let input = LayoutInput {
                bar_width: bar.mon.rect.width(),
                dpi,
                app_name_text: px(self.g.fonts.text_width(&app_name, name_style)),
                title_texts: titles
                    .iter()
                    .map(|t| px(self.g.fonts.text_width(t, title_style)))
                    .collect(),
                status_contents: status_widths,
                tray_icons: vec![px(icon_pt); tray_keys.len()],
                has_hidden_tray: has_hidden,
            };
            let lay = layout(&input, &self.metrics);
            let sig = Signature {
                app_name: app_name.clone(),
                titles: titles.clone(),
                clock: statuses.first().map(Status::signature).unwrap_or_default(),
                dark,
                status: statuses
                    .iter()
                    .map(Status::signature)
                    .chain(std::iter::once(format!("{open:?}")))
                    .collect(),
                tray: tray_sig.clone(),
                size: bar.layer.size(),
            };
            if !force && sig == bar.signature {
                continue;
            }
            let r = self.paint_bar(bi, &lay, &statuses, &tray_keys, &app_name, &titles);
            if let Err(e) = r {
                tracing::warn!("menu bar draw failed: {e}");
            }
            let bar = &mut self.bars[bi];
            bar.layout = lay;
            bar.status = statuses.clone();
            bar.tray = tray_keys
                .iter()
                .take(bar.layout.tray.len())
                .copied()
                .collect();
            bar.signature = sig;
        }
    }

    fn paint_bar(
        &mut self,
        bi: usize,
        lay: &Layout,
        statuses: &[Status],
        tray: &[IconKey],
        app_name: &str,
        titles: &[String],
    ) -> Result<()> {
        let color = self.text_color();
        let dark = self.dark;
        let open = self.open_slot.filter(|(b, _)| *b == bi).map(|(_, s)| s);
        let font = tokens::MENU_BAR_FONT_SIZE.value;
        let icon_pt = tokens::MENU_BAR_STATUS_ICON.value;
        let radius = tokens::MENU_BAR_HIGHLIGHT_RADIUS.value;
        let bar = &self.bars[bi];
        let scale = bar.layer.scale;
        let h_dip = bar.layer.size().1 as f32 / scale;
        let dip = |px: i32| px as f32 / scale;
        let fonts = &self.g.fonts;
        let wic = &self.g.wic;
        let tray_icons: Vec<Option<TrayIcon>> = tray
            .iter()
            .map(|k| self.tray.iter().find(|i| i.key == *k).cloned())
            .collect();
        let cache = &mut self.icons;
        let _ = wic;
        bar.layer.draw(|ctx| {
            // Highlight of the open menu's title (MB-03).
            let menu_slots: Vec<_> = lay
                .logo
                .iter()
                .chain(lay.app_name.iter())
                .chain(lay.titles.iter())
                .copied()
                .collect();
            if let Some(s) = open.and_then(|i| menu_slots.get(i)) {
                let hl = if dark {
                    Color::rgba(1.0, 1.0, 1.0, 0.18)
                } else {
                    Color::rgba(0.0, 0.0, 0.0, 0.12)
                };
                paint::fill_rounded(
                    ctx,
                    RectF::new(dip(s.x), 2.0, dip(s.w), h_dip - 4.0),
                    radius,
                    hl,
                )?;
            }
            if let Some(s) = lay.logo {
                status::draw_logo(ctx, RectF::new(dip(s.x), 0.0, dip(s.w), h_dip), color)?;
            }
            if let Some(s) = lay.app_name {
                let l = fonts.layout(
                    app_name,
                    TextStyle {
                        size: font,
                        weight: Weight::Bold,
                    },
                    f32::MAX,
                    h_dip,
                )?;
                paint::text(ctx, &l, dip(s.x) + 10.0, 0.0, color)?;
            }
            for (i, s) in lay.titles.iter().enumerate() {
                let l = fonts.layout(
                    &titles[i],
                    TextStyle {
                        size: font,
                        weight: Weight::Regular,
                    },
                    f32::MAX,
                    h_dip,
                )?;
                paint::text(ctx, &l, dip(s.x) + 10.0, 0.0, color)?;
            }
            let pad = dip(pt_to_px(
                tokens::MENU_BAR_STATUS_PADDING.value,
                (scale * 96.0) as u32,
            ));
            for (i, s) in lay.status.iter().enumerate() {
                let cx = dip(s.x) + dip(s.w) / 2.0;
                let cy = h_dip / 2.0;
                match &statuses[i] {
                    Status::Clock(t) => {
                        let l = fonts.layout(
                            t,
                            TextStyle {
                                size: font,
                                weight: Weight::Regular,
                            },
                            f32::MAX,
                            h_dip,
                        )?;
                        paint::text(ctx, &l, dip(s.x) + pad, 0.0, color)?;
                    }
                    Status::ControlCenter => {
                        status::draw_control_center(ctx, cx, cy, icon_pt * 0.85, color)?
                    }
                    Status::Search => status::draw_search(ctx, cx, cy, icon_pt * 0.9, color)?,
                    Status::Input(t) => {
                        let l = fonts.layout(
                            t,
                            TextStyle {
                                size: font - 2.0,
                                weight: Weight::Medium,
                            },
                            f32::MAX,
                            h_dip,
                        )?;
                        let (tw, _) = mindoms_ui::Fonts::measure(&l);
                        let bw = (tw + 8.0).max(icon_pt * 0.8 + 8.0);
                        let box_r = RectF::new(cx - bw / 2.0, cy - 8.0, bw, 16.0);
                        paint::stroke_rounded(ctx, box_r, 4.0, 1.0, color)?;
                        paint::text(ctx, &l, cx - tw / 2.0, 0.0, color)?;
                    }
                    Status::Battery { percent, charging } => {
                        status::draw_battery(ctx, cx, cy, icon_pt, *percent, *charging, color)?
                    }
                    Status::Wifi { bars, connected } => {
                        status::draw_wifi(ctx, cx, cy, icon_pt, *bars, *connected, color)?
                    }
                    Status::Sound {
                        percent,
                        muted,
                        headphones,
                    } => status::draw_sound(
                        ctx,
                        cx,
                        cy,
                        icon_pt * 0.95,
                        *percent,
                        *muted,
                        *headphones,
                        color,
                    )?,
                    Status::Bluetooth => status::draw_bluetooth(ctx, cx, cy, icon_pt, color)?,
                }
            }
            for (i, s) in lay.tray.iter().enumerate() {
                let Some(Some(icon)) = tray_icons.get(i) else {
                    continue;
                };
                let Some(hicon) = tray_host::hicon(icon) else {
                    continue;
                };
                let size_px = ((icon_pt * scale).round() as i32 * 4).clamp(16, 256);
                let key = (icon.icon_copy.unwrap_or(0), dark, size_px);
                if cache.len() > ICON_CACHE_MAX {
                    cache.clear();
                }
                let bmp = match cache.get(&key) {
                    Some(b) => b.clone(),
                    None => {
                        let b = mindoms_ui::icon::mono_bitmap(ctx, hicon, size_px, color)?;
                        cache.insert(key, b.clone());
                        b
                    }
                };
                // Snap to whole pixels (MB-24).
                let w_px = (icon_pt * scale).round();
                let x = ((s.x as f32 + (s.w as f32 - w_px) / 2.0).round()) / scale;
                let y = (((bar.layer.size().1 as f32) - w_px) / 2.0).round() / scale;
                paint::bitmap(
                    ctx,
                    &bmp.into(),
                    RectF::new(x, y, w_px / scale, w_px / scale),
                    1.0,
                )?;
            }
            if let Some(s) = lay.overflow {
                status::draw_chevron(ctx, dip(s.x) + dip(s.w) / 2.0, h_dip / 2.0, icon_pt, color)?;
            }
            Ok(())
        })
    }

    fn hit(&self, h: HWND, x: i32) -> Option<(usize, Hit)> {
        let bi = self.bars.iter().position(|b| b.hwnd == h)?;
        let b = &self.bars[bi];
        let inside = |s: &mindoms_core::menubar::Slot| x >= s.x && x < s.x + s.w;
        let menus: Vec<_> = b
            .layout
            .logo
            .iter()
            .chain(b.layout.app_name.iter())
            .chain(b.layout.titles.iter())
            .collect();
        if let Some(i) = menus.iter().position(|s| inside(s)) {
            return Some((bi, Hit::Menu(i)));
        }
        if let Some(i) = b.layout.status.iter().position(inside) {
            let s = b.layout.status[i];
            return Some((bi, Hit::Status(b.status.get(i)?.clone(), s.x + s.w / 2)));
        }
        if let Some(i) = b.layout.tray.iter().position(inside) {
            let s = b.layout.tray[i];
            return Some((bi, Hit::Tray(*b.tray.get(i)?, s.x + s.w / 2)));
        }
        if let Some(s) = b.layout.overflow.filter(|s| inside(s)) {
            return Some((bi, Hit::Overflow(s.x)));
        }
        None
    }

    // ---- Menus ------------------------------------------------------------------------

    fn fmt(&self, id: &str, key: &str, val: &str) -> String {
        let mut a = FluentArgs::new();
        a.set(key, val.to_owned());
        self.l10n.format(id, Some(&a))
    }

    fn system_menu(&self) -> Vec<Entry<Action>> {
        let t = |id: &str| self.l10n.format(id, None);
        let user = std::env::var("USERNAME").unwrap_or_default();
        let recent: Vec<Entry<Action>> = match actions::recent_items() {
            v if v.is_empty() => vec![Entry::disabled(t("sys-recent-none"), Action::Nothing)],
            v => v
                .into_iter()
                .map(|(n, p)| Entry::item(n, Action::Recent(p)))
                .collect(),
        };
        vec![
            Entry::item(t("sys-about"), Action::Sys(Sys::About)),
            Entry::item(t("sys-about-mindoms"), Action::Sys(Sys::AboutMindoms)),
            Entry::Separator,
            Entry::item(t("sys-settings"), Action::Sys(Sys::Settings)),
            Entry::item(t("sys-store"), Action::Sys(Sys::Store)),
            Entry::Separator,
            Entry::Submenu {
                text: t("sys-recent"),
                enabled: true,
                children: recent,
            },
            Entry::Separator,
            Entry::item(t("sys-force-quit"), Action::Sys(Sys::ForceQuit)),
            Entry::Separator,
            Entry::item(t("sys-sleep"), Action::Sys(Sys::Sleep)),
            Entry::item(t("sys-restart"), Action::Sys(Sys::Restart)),
            Entry::item(t("sys-shutdown"), Action::Sys(Sys::ShutDown)),
            Entry::Separator,
            Entry::item(t("sys-lock"), Action::Sys(Sys::Lock)),
            Entry::item(
                self.fmt("sys-logout", "user", &user),
                Action::Sys(Sys::LogOut),
            ),
            Entry::Separator,
            Entry::item(t("sys-restart-shell"), Action::Sys(Sys::RestartShell)),
            Entry::item(t("sys-quit"), Action::Sys(Sys::Quit)),
        ]
    }

    fn app_menu(&self, fg: &ForegroundApp) -> Vec<Entry<Action>> {
        let name = &fg.name;
        let exe = mindoms_common::windows_info::exe_of(hwnd_from_id(fg.window));
        let mut v = vec![
            Entry::item(
                self.fmt("app-about", "app", name),
                Action::AppAbout(fg.id.clone(), exe),
            ),
            Entry::Separator,
            Entry::Item {
                text: self.l10n.format("app-settings", None),
                shortcut: Some(keys_text(mindoms_core::menu::APP_SETTINGS_KEYS)),
                enabled: true,
                checked: false,
                action: Action::AppSettings(fg.window),
            },
            Entry::Separator,
            Entry::item(
                self.fmt("app-hide", "app", name),
                Action::AppHide(fg.id.clone()),
            ),
            Entry::item(
                self.l10n.format("app-hide-others", None),
                Action::AppHideOthers(fg.id.clone()),
            ),
            Entry::item(self.l10n.format("app-show-all", None), Action::AppShowAll),
        ];
        if fg.id != AppId::FileManager {
            v.push(Entry::Separator);
            v.push(Entry::item(
                self.fmt("app-quit", "app", name),
                Action::AppQuit(fg.id.clone()),
            ));
        }
        v
    }

    fn window_menu(&self, fg: &ForegroundApp) -> Vec<Entry<Action>> {
        let t = |id: &str| self.l10n.format(id, None);
        let mut v = vec![
            Entry::item(t("menu-window-minimize"), Action::Minimize(fg.window)),
            Entry::item(t("menu-window-zoom"), Action::Zoom(fg.window)),
            Entry::Separator,
            Entry::item(
                t("menu-window-bring-all"),
                Action::BringAllToFront(fg.id.clone()),
            ),
        ];
        let wins = apps::windows_of(&fg.id);
        if !wins.is_empty() {
            v.push(Entry::Separator);
        }
        // SAFETY: no arguments.
        let current = unsafe { GetForegroundWindow() };
        for w in wins.into_iter().take(20) {
            v.push(Entry::Item {
                text: title(w),
                shortcut: None,
                enabled: true,
                checked: w == current,
                action: Action::Focus(mindoms_common::win::hwnd_id(w)),
            });
        }
        v
    }

    fn title_menu(&self, fg: &ForegroundApp, k: usize) -> Vec<Entry<Action>> {
        match &fg.source {
            MenuSource::Win32(menu) => appmenu::open_win32_menu(fg.window, *menu, k)
                .map(|items| convert_items(fg.window, &items))
                .unwrap_or_default(),
            MenuSource::Generic { file_manager } => {
                match appmenu::generic_titles(*file_manager).get(k) {
                    Some(GenericTitle::Table(m)) => m
                        .items
                        .iter()
                        .map(|c| match c {
                            None => Entry::Separator,
                            Some(c) => Entry::Item {
                                text: self.l10n.format(c.message_id, None),
                                shortcut: Some(keys_text(c.keys)),
                                enabled: true,
                                checked: false,
                                action: Action::Keys(fg.window, c.keys),
                            },
                        })
                        .collect(),
                    Some(GenericTitle::Window) => self.window_menu(fg),
                    Some(GenericTitle::Help) => vec![Entry::item(
                        self.l10n.format("menu-help-search", None),
                        Action::HelpSearch,
                    )],
                    None => Vec::new(),
                }
            }
        }
    }

    fn status_menu(&self, s: &Status) -> Vec<Entry<Action>> {
        let t = |id: &str| self.l10n.format(id, None);
        match s {
            Status::Clock(_) => vec![
                Entry::disabled(
                    status::long_date(clock_locale(self.l10n.locale())),
                    Action::Nothing,
                ),
                Entry::Separator,
                Entry::item(t("clock-settings"), Action::ClockSettings),
            ],
            Status::Battery { percent, charging } => vec![
                Entry::disabled(
                    self.fmt("battery-percent", "percent", &percent.to_string()),
                    Action::Nothing,
                ),
                Entry::disabled(
                    t(if *charging {
                        "battery-source-ac"
                    } else {
                        "battery-source-battery"
                    }),
                    Action::Nothing,
                ),
                Entry::Separator,
                Entry::item(t("battery-settings"), Action::Sys(Sys::Settings)),
            ],
            Status::Wifi { .. } => {
                let probe = crate::probe::snapshot();
                let head = match probe.wifi {
                    crate::probe::Wifi::Connected { name: Some(n), .. } => {
                        self.fmt("wifi-connected-name", "name", &n)
                    }
                    crate::probe::Wifi::Connected { name: None, .. } => t("wifi-connected"),
                    _ => t("wifi-disconnected"),
                };
                vec![
                    Entry::disabled(head, Action::Nothing),
                    Entry::Separator,
                    Entry::item(
                        t("wifi-settings"),
                        Action::OpenUri("ms-settings:network-wifi".into()),
                    ),
                ]
            }
            Status::Sound { percent, muted, .. } => {
                let mut v = vec![
                    Entry::disabled(
                        self.fmt("sound-volume", "percent", &percent.to_string()),
                        Action::Nothing,
                    ),
                    Entry::Separator,
                ];
                for p in [0u8, 25, 50, 75, 100] {
                    v.push(Entry::Item {
                        text: format!("{p}%"),
                        shortcut: None,
                        enabled: true,
                        checked: !*muted && percent.abs_diff(p) <= 12,
                        action: Action::Volume(Some(p), Some(false)),
                    });
                }
                v.push(Entry::Item {
                    text: t("sound-mute"),
                    shortcut: None,
                    enabled: true,
                    checked: *muted,
                    action: Action::Volume(None, Some(!*muted)),
                });
                v.push(Entry::Separator);
                v.push(Entry::item(
                    t("sound-settings"),
                    Action::OpenUri("ms-settings:sound".into()),
                ));
                v
            }
            Status::Bluetooth => vec![
                Entry::disabled(t("bluetooth"), Action::Nothing),
                Entry::Separator,
                Entry::item(
                    t("bluetooth-settings"),
                    Action::OpenUri("ms-settings:bluetooth".into()),
                ),
            ],
            _ => Vec::new(),
        }
    }

    fn overflow_menu(&self) -> Vec<Entry<Action>> {
        let mut v = Vec::new();
        let mut toggles = Vec::new();
        for i in &self.tray {
            let program = tray_host::program_name(i);
            let name = display_name(&i.tip, &program);
            v.push(Entry::item(name.clone(), Action::TrayOpen(i.key)));
            let exe = tray_host::program_path(i);
            let id = i.key.pref_id();
            toggles.push(Entry::Item {
                text: name,
                shortcut: None,
                enabled: true,
                checked: self.settings.tray.in_menu_bar(&exe, &id),
                action: Action::TrayToggle { exe, id },
            });
        }
        if !toggles.is_empty() {
            v.push(Entry::Separator);
            v.push(Entry::Submenu {
                text: self.l10n.format("tray-show-in-bar", None),
                enabled: true,
                children: toggles,
            });
        }
        v
    }

    fn toggle_tray(&mut self, exe: &str, id: &str) {
        let mut prefs = self.settings.tray.icons.clone();
        match prefs.iter_mut().find(|p| p.exe == exe && p.id == id) {
            Some(p) => p.in_menu_bar = !p.in_menu_bar,
            None => prefs.push(mindoms_core::settings::TrayPref {
                exe: exe.to_owned(),
                id: id.to_owned(),
                in_menu_bar: false,
            }),
        }
        let items: Vec<String> = prefs
            .iter()
            .map(|p| {
                format!(
                    "{{ exe = {}, id = {}, in_menu_bar = {} }}",
                    toml_str(&p.exe),
                    toml_str(&p.id),
                    p.in_menu_bar
                )
            })
            .collect();
        self.settings.tray.icons = prefs;
        ipc::send(
            SHELL_CLASS,
            &Message::Set {
                key: "tray.icons".into(),
                value: format!("[{}]", items.join(", ")),
            },
            1000,
        );
        self.redraw(true);
    }

    fn confirm_texts(&self) -> ConfirmTexts {
        let t = |id: &str| self.l10n.format(id, None);
        ConfirmTexts {
            restart: (t("confirm-restart"), t("confirm-restart-title")),
            shutdown: (t("confirm-shutdown"), t("confirm-shutdown-title")),
            logout: (t("confirm-logout"), t("confirm-logout-title")),
            about: (t("about-title"), self.about_body()),
        }
    }

    fn about_body(&self) -> String {
        let mut a = FluentArgs::new();
        a.set("version", mindoms_common::VERSION);
        a.set(
            "folder",
            mindoms_ui::text::bundled_font_dir()
                .to_string_lossy()
                .into_owned(),
        );
        self.l10n.format("about-body", Some(&a))
    }

    fn input_menu(&self) -> Vec<Entry<Action>> {
        // Listed by locale name; choosing one asks the foreground window to switch (MB-26).
        let mut layouts = [HKL::default(); 32];
        // SAFETY: valid buffer.
        let n = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) }.max(0) as usize;
        // SAFETY: plain queries.
        let current =
            unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)) };
        let mut v: Vec<Entry<Action>> = layouts[..n.min(32)]
            .iter()
            .map(|&hkl| Entry::Item {
                text: layout_name(hkl),
                shortcut: None,
                enabled: true,
                checked: hkl == current,
                action: Action::Keys(
                    u64::MAX,
                    Keys {
                        ctrl: false,
                        shift: false,
                        alt: false,
                        vk: (hkl.0 as usize & 0xFFFF) as u16,
                    },
                ),
            })
            .collect();
        v.push(Entry::Separator);
        v.push(Entry::item(
            self.l10n.format("input-settings", None),
            Action::Sys(Sys::Settings),
        ));
        v
    }
}

fn layout_name(hkl: HKL) -> String {
    let langid = (hkl.0 as usize & 0xFFFF) as u32;
    let mut name = [0u16; 85];
    // SAFETY: valid buffers.
    unsafe {
        let n = windows::Win32::Globalization::LCIDToLocaleName(langid, Some(&mut name), 0);
        if n <= 1 {
            return format!("{langid:04X}");
        }
        let mut disp = [0u16; 128];
        let tag = windows::core::PCWSTR(name.as_ptr());
        let m = windows::Win32::Globalization::GetLocaleInfoEx(
            tag,
            windows::Win32::Globalization::LOCALE_SLOCALIZEDDISPLAYNAME,
            Some(&mut disp),
        );
        if m > 1 {
            String::from_utf16_lossy(&disp[..m as usize - 1])
        } else {
            String::from_utf16_lossy(&name[..n as usize - 1])
        }
    }
}

fn toml_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn keys_text(k: Keys) -> String {
    let mut parts = Vec::new();
    if k.ctrl {
        parts.push("Ctrl".to_owned());
    }
    if k.shift {
        parts.push("Shift".to_owned());
    }
    if k.alt {
        parts.push("Alt".to_owned());
    }
    let key = match k.vk {
        0x25 => "←".to_owned(),
        0x26 => "↑".to_owned(),
        0x27 => "→".to_owned(),
        0xBC => ",".to_owned(),
        v if (0x30..=0x5A).contains(&v) => char::from(v as u8).to_string(),
        v => format!("#{v:02X}"),
    };
    parts.push(key);
    parts.join("+")
}

fn convert_items(window: u64, items: &[MenuItem]) -> Vec<Entry<Action>> {
    items
        .iter()
        .map(|i| match i {
            MenuItem::Separator => Entry::Separator,
            MenuItem::Command {
                label,
                shortcut,
                enabled,
                checked,
                item,
            } => Entry::Item {
                text: label.clone(),
                shortcut: shortcut.clone(),
                enabled: *enabled,
                checked: *checked,
                action: Action::Win32(window, *item),
            },
            MenuItem::Submenu {
                label,
                enabled,
                children,
            } => Entry::Submenu {
                text: label.clone(),
                enabled: *enabled,
                children: convert_items(window, children),
            },
        })
        .collect()
}

// ---- Clicks -------------------------------------------------------------------------------

fn on_click(h: HWND, x: i32, right: bool) {
    let Some(Some((bi, hit))) = with(|a| a.hit(h, x)) else {
        return;
    };
    match hit {
        Hit::Menu(i) => open_menus(bi, i),
        Hit::Tray(key, cx) => {
            let r = window_rect(h);
            tray_host::click(key, right, r.left + cx, r.bottom);
        }
        Hit::Overflow(sx) => {
            let r = window_rect(h);
            if let Some(entries) = with(|a| a.overflow_menu()) {
                let out = popup::track(
                    &entries,
                    r.left + sx,
                    r.bottom,
                    Align::TopLeft,
                    |_| None,
                    false,
                );
                if let Some(Action::TrayOpen(k)) = &out.chosen {
                    tray_host::click(*k, true, r.left + sx, r.bottom);
                } else if let Some(Action::TrayToggle { exe, id }) = &out.chosen {
                    with(|a| a.toggle_tray(exe, id));
                }
            }
        }
        Hit::Status(s, cx) => {
            let r = window_rect(h);
            match (&s, right) {
                (Status::ControlCenter, _) => actions::open_quick_settings(),
                (Status::Search, _) => actions::open_search(),
                (Status::Clock(_), false) => actions::send_keys(
                    Keys {
                        ctrl: false,
                        shift: false,
                        alt: false,
                        vk: b'N' as u16,
                    },
                    true,
                ),
                (Status::Input(_), _) => {
                    let Some(entries) = with(|a| a.input_menu()) else {
                        return;
                    };
                    // SAFETY: no arguments.
                    let fg = unsafe { GetForegroundWindow() };
                    let out = popup::track(
                        &entries,
                        r.left + cx,
                        r.bottom,
                        Align::TopLeft,
                        |_| None,
                        true,
                    );
                    match out.chosen {
                        Some(Action::Keys(u64::MAX, k)) => {
                            let hkl = layout_for(k.vk);
                            // SAFETY: posting never blocks (MB-26).
                            unsafe {
                                let _ = PostMessageW(
                                    Some(fg),
                                    WM_INPUTLANGCHANGEREQUEST,
                                    WPARAM(0),
                                    LPARAM(hkl.0 as isize),
                                );
                            }
                        }
                        Some(Action::Sys(Sys::Settings)) => {
                            actions::shell_open("ms-settings:keyboard")
                        }
                        _ => {}
                    }
                }
                _ => {
                    let Some((entries, texts)) = with(|a| (a.status_menu(&s), a.confirm_texts()))
                    else {
                        return;
                    };
                    if entries.is_empty() {
                        return;
                    }
                    let out = popup::track(
                        &entries,
                        r.left + cx,
                        r.bottom,
                        Align::TopLeft,
                        |_| None,
                        true,
                    );
                    match out.chosen {
                        Some(Action::Sys(Sys::Settings)) if matches!(s, Status::Battery { .. }) => {
                            actions::shell_open("ms-settings:batterysaver")
                        }
                        Some(a) => actions::run(&a, &texts),
                        None => {}
                    }
                }
            }
        }
    }
}

fn layout_for(langid: u16) -> HKL {
    let mut layouts = [HKL::default(); 32];
    // SAFETY: valid buffer.
    let n = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) }.max(0) as usize;
    layouts[..n.min(32)]
        .iter()
        .copied()
        .find(|h| (h.0 as usize & 0xFFFF) as u16 == langid)
        .unwrap_or_default()
}

/// Open the menu of slot `i` on bar `bi`, following hover switches (MB-16).
fn open_menus(bi: usize, mut i: usize) {
    let now = now_ms();
    let Some(TitleAction::Open(_)) = with(|a| a.tracker.on_click(i, now)) else {
        return;
    };
    loop {
        let Some(Some(prep)) = with(|a| {
            let bar = a.bars.get(bi)?;
            let r = window_rect(bar.hwnd);
            let slots: Vec<(i32, i32)> = bar
                .layout
                .logo
                .iter()
                .chain(bar.layout.app_name.iter())
                .chain(bar.layout.titles.iter())
                .map(|s| (r.left + s.x, s.w))
                .collect();
            let (sx, _) = *slots.get(i)?;
            let entries = match (i, &a.fg) {
                (0, _) => a.system_menu(),
                (1, Some(fg)) => a.app_menu(fg),
                (k, Some(fg)) => a.title_menu(fg, k - 2),
                _ => return None,
            };
            let win32 = match &a.fg {
                Some(ForegroundApp {
                    source: MenuSource::Win32(_),
                    window,
                    ..
                }) if i >= 2 => Some(*window),
                _ => None,
            };
            a.tracker.on_opened(i);
            a.open_slot = Some((bi, i));
            a.redraw(true);
            Some((entries, sx, r, slots, win32, a.confirm_texts()))
        }) else {
            return;
        };
        let (entries, sx, r, slots, win32, texts) = prep;
        let current = i;
        let bar_rect = r;
        let probe = move |p: POINT| {
            if p.y < bar_rect.top || p.y >= bar_rect.bottom {
                return None;
            }
            slots
                .iter()
                .position(|&(x, w)| p.x >= x && p.x < x + w)
                .filter(|&j| j != current)
        };
        let out = popup::track(&entries, sx, r.bottom, Align::TopLeft, probe, true);
        with(|a| {
            a.tracker.on_closed(now_ms());
            a.open_slot = None;
            a.redraw(true);
        });
        if let Some(w) = win32 {
            if !matches!(out.chosen, Some(Action::Win32(..))) {
                appmenu::finish_win32_menu(w, None);
            }
        }
        if let Some(a) = out.chosen {
            actions::run(&a, &texts);
        }
        match out.switch_to {
            Some(j) => i = j,
            None => break,
        }
    }
}

// ---- Start-up ------------------------------------------------------------------------------

pub fn start(l10n: Localizer) -> Result<()> {
    msgloop::register_class(BAR_CLASS, Some(bar_proc));
    let mut g = Graphics::new()?;
    g.fonts.set_locale(l10n.locale().tag());
    let settings = mindoms_common::settings::load(&paths::settings_file());
    let dark = theme::is_dark(settings.general.appearance);
    APP.with(|a| {
        *a.borrow_mut() = Some(App {
            g,
            l10n,
            settings,
            metrics: LayoutMetrics::default(),
            bars: Vec::new(),
            fg: None,
            dark,
            tray: Vec::new(),
            icons: HashMap::new(),
            tracker: MenuTracker::default(),
            full_screen: HashSet::new(),
            last_tick_ms: 0,
            open_slot: None,
            wall_dark_text: None,
        })
    });
    with(|a| {
        a.sync_monitors();
        a.tick();
    });
    Ok(())
}

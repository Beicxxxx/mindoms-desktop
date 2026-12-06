//! The Dock: model, layout, windows and drawing (spec 05).
//!
//! Three windows, as DK-01 lays out: a background window with the glass that also takes all
//! mouse input, a click-through window that holds the live thumbnails of minimized windows,
//! and a click-through icon window on top that draws icons, indicators, labels and the
//! dragged icon over a larger area (DK-02).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use mindoms_common::ipc::{self, SHELL_CLASS};
use mindoms_common::win::{hwnd_from_id, hwnd_id, now_ms};
use mindoms_common::windows_info::{
    app_id_of, exe_of, frame_bounds, is_cloaked, is_minimized, is_shell_window, is_visible,
    is_window, pid_of, title,
};
use mindoms_common::{apps, paths, protect};
use mindoms_core::apps::identity::{merge_with_pinned, AppId, PinnedIdentity};
use mindoms_core::apps::list::{AppEntry, AppList, RunningApp};
use mindoms_core::apps::pinned::PinnedList;
use mindoms_core::dock::autohide::{AutoHideState, HideInputs};
use mindoms_core::dock::bounce::{AttentionLimiter, Bounce, LaunchBounce};
use mindoms_core::dock::layout::{self as dl, DockMetrics};
use mindoms_core::dock::magnify::{self, Smoother};
use mindoms_core::dock::smart_hide::{self, Candidate, Foreground, LAUNCH_FOCUS_GRACE_MS};
use mindoms_core::dock::{item_order, DockItem};
use mindoms_core::geometry::{pt_to_px, px_to_pt, Edge, Point, Rect};
use mindoms_core::ipc::Message;
use mindoms_core::settings::{AutoHide, DockColor, DockPosition, IndicatorStyle, Settings};
use mindoms_core::tokens;
use mindoms_i18n::Localizer;
use mindoms_ui::glass::GlassParams;
use mindoms_ui::paint::{self, Color, RectF};
use mindoms_ui::{theme, window, Graphics, Layer, TextStyle, Weight};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap1, ID2D1DeviceContext, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, GetCursorPos, GetForegroundWindow,
    GetWindowLongW, KillTimer, SetTimer, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST,
    MONITORINFOF_PRIMARY, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use crate::icons::Icons;
use crate::launch;
use crate::STEM;

pub const BG_CLASS: &str = "Mindoms.Dock.Background";
pub const THUMB_CLASS: &str = "Mindoms.Dock.Thumbnails";
pub const ICON_CLASS: &str = "Mindoms.Dock.Icons";
pub const ZONE_CLASS: &str = "Mindoms.Dock.Input";
pub const POOF_CLASS: &str = "Mindoms.Dock.Poof";

/// A layered window at alpha 1/255: invisible, but it takes mouse input over its whole area.
fn create_zone_window() -> Result<HWND> {
    use mindoms_common::win::WideString;
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, SetLayeredWindowAttributes, LWA_ALPHA, WS_EX_TOPMOST, WS_POPUP,
    };
    let name = WideString::new(ZONE_CLASS);
    // SAFETY: registered class; strings outlive the call.
    unsafe {
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            name.as_pcwstr(),
            name.as_pcwstr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(mindoms_common::msgloop::instance()),
            None,
        )?;
        SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA)?;
        Ok(h)
    }
}

pub const TIMER_FRAME: usize = 10;
pub const TIMER_POLL: usize = 11;
pub const TIMER_TICK: usize = 12;
pub const TIMER_REFRESH: usize = 13;
pub const TIMER_DISPLAYS: usize = 14;

const RECYCLE_BIN: &str = "shell:RecycleBinFolder";
const DOWNLOADS: &str = "shell:Downloads";

/// Identity of a Dock slot.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    App(AppId),
    Launcher,
    Separator,
    Downloads,
    Folder(String),
    Min(u64),
    Trash,
}

impl From<&DockItem> for Key {
    fn from(d: &DockItem) -> Self {
        match d {
            DockItem::App(a) => Key::App(a.clone()),
            DockItem::Launcher => Key::Launcher,
            DockItem::Separator => Key::Separator,
            DockItem::Downloads => Key::Downloads,
            DockItem::Folder(f) => Key::Folder(f.clone()),
            DockItem::Minimized(w) => Key::Min(*w),
            DockItem::Trash => Key::Trash,
        }
    }
}

/// One slot on screen, with its in/out animation (DK-13) and smoothed position.
#[derive(Debug, Clone)]
pub struct Slot {
    pub key: Key,
    /// 0 = collapsed, 1 = full width.
    pub present: f32,
    pub target: f32,
    /// Centre along the axis, icon-window pixels; `None` until first laid out.
    pub pos: Option<Smoother>,
}

/// Merge a new key order into the current slots: kept keys take the new order, new keys
/// appear collapsed and grow, vanished keys stay next to their old neighbour and shrink.
pub fn merge_slots(old: &[Slot], new: &[Key]) -> Vec<Slot> {
    let mut out: Vec<Slot> = new
        .iter()
        .map(|k| match old.iter().find(|s| &s.key == k) {
            Some(s) => Slot {
                target: 1.0,
                ..s.clone()
            },
            None => Slot {
                key: k.clone(),
                present: 0.0,
                target: 1.0,
                pos: None,
            },
        })
        .collect();
    for (i, s) in old.iter().enumerate() {
        if new.contains(&s.key) || s.present <= 0.0 {
            continue;
        }
        // Insert after the nearest earlier old slot that is still there.
        let at = old[..i]
            .iter()
            .rev()
            .find_map(|p| out.iter().position(|o| o.key == p.key))
            .map_or(0, |p| p + 1);
        out.insert(
            at,
            Slot {
                target: 0.0,
                ..s.clone()
            },
        );
    }
    out
}

#[derive(Debug, Clone)]
struct MonitorInfo {
    device: String,
    rect: Rect,
    dpi: u32,
    primary: bool,
}

unsafe extern "system" fn mon_cb(
    m: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: windows::Win32::Foundation::LPARAM,
) -> windows::core::BOOL {
    // SAFETY: `data` is the Vec below, alive during the enumeration.
    let out = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: cbSize announces the extended struct.
    if unsafe { GetMonitorInfoW(m, &mut info.monitorInfo as *mut MONITORINFO) }.as_bool() {
        let (mut dx, mut dy) = (96, 96);
        // SAFETY: valid out pointers.
        let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        let r = info.monitorInfo.rcMonitor;
        out.push(MonitorInfo {
            device: mindoms_common::win::from_wide(&info.szDevice),
            rect: Rect::new(r.left, r.top, r.right, r.bottom),
            dpi: dx.max(96),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    windows::core::BOOL(1)
}

/// The Dock's monitor: the one named in the settings if present, else the primary (DK-03).
fn dock_monitor(name: Option<&str>) -> Option<MonitorInfo> {
    let mut v: Vec<MonitorInfo> = Vec::new();
    // SAFETY: the callback only touches `v`.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(mon_cb),
            windows::Win32::Foundation::LPARAM(&mut v as *mut _ as isize),
        );
    }
    let named = name.and_then(|n| v.iter().position(|m| m.device.eq_ignore_ascii_case(n)));
    let i = named.or_else(|| v.iter().position(|m| m.primary))?;
    Some(v.swap_remove(i))
}

/// Everything about where the Dock is, in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Geo {
    pub monitor: Rect,
    pub device: String,
    pub dpi: u32,
    pub position: DockPosition,
    pub icon_pt: f32,
    pub icon: f32,
    pub pad: f32,
    pub gap: f32,
    /// Background at full width for the present slots (screen).
    pub bg: Rect,
    /// Icon and thumbnail windows (screen).
    pub win: Rect,
    /// Magnification factor of each slot (DK-12); all 1 when off.
    pub scales: Vec<f32>,
}

impl Geo {
    pub fn horizontal(&self) -> bool {
        self.position == DockPosition::Bottom
    }

    pub fn edge(&self) -> Edge {
        match self.position {
            DockPosition::Bottom => Edge::Bottom,
            DockPosition::Left => Edge::Left,
            DockPosition::Right => Edge::Right,
        }
    }

    /// Screen point → (along, across) in icon-window pixels.
    pub fn local(&self, p: Point) -> (f32, f32) {
        let x = (p.x - self.win.left) as f32;
        let y = (p.y - self.win.top) as f32;
        if self.horizontal() {
            (x, y)
        } else {
            (y, x)
        }
    }

    /// Distance from the background's inner edge toward the screen centre (positive = off
    /// the Dock), in pixels.
    pub fn off_dock(&self, p: Point) -> i32 {
        match self.position {
            DockPosition::Bottom => self.bg.top - p.y,
            DockPosition::Left => p.x - self.bg.right,
            DockPosition::Right => self.bg.left - p.x,
        }
    }
}

pub struct Wins {
    pub bg: HWND,
    /// Nearly invisible input window over the magnified area (DK-02): shown only while the
    /// pointer is over a magnifying Dock, so magnified icons above the background still
    /// take clicks.
    pub zone: HWND,
    zone_rect: Option<Rect>,
    pub thumb: HWND,
    pub icon: HWND,
    bg_layer: Layer,
    layer: Layer,
    /// Click-through window for the removal cloud (DK-30), shown only while it plays.
    poof: HWND,
    poof_layer: Layer,
    /// Rects last applied (screen), and whether shown.
    placed: Option<(Rect, Rect)>,
}

#[derive(Debug, Clone)]
pub struct Press {
    pub key: Option<Key>,
    pub at: Point,
    pub right: bool,
}

#[derive(Debug, Clone)]
pub struct Drag {
    pub id: AppId,
    pub pinned_index: Option<usize>,
    pub cursor: Point,
}

/// A removal cloud being played (DK-30).
pub struct Poof {
    start: Instant,
    /// Window rect (screen pixels).
    rect: Rect,
    icon: Option<ID2D1Bitmap1>,
}

#[derive(Debug, Clone)]
pub struct Resize {
    pub start_icon: f32,
    pub start: Point,
    pub icon: f32,
    pub position: DockPosition,
}

enum Bouncing {
    Launch(LaunchBounce),
    Once(Bounce),
}

pub struct App {
    pub g: Graphics,
    res: ID2D1DeviceContext,
    pub icons: Icons,
    pub l10n: Localizer,
    pub settings: Settings,
    dark: bool,
    pub pinned: PinnedList,
    list: AppList,
    pub apps: Vec<AppEntry>,
    /// Executable of each running app, from its first window.
    pub exes: HashMap<AppId, String>,
    pub minimized: Vec<u64>,
    pub trash_empty: bool,
    pub downloads: Option<PathBuf>,
    pub slots: Vec<Slot>,
    pub wins: Option<Wins>,
    pub geo: Option<Geo>,
    hide: AutoHideState,
    pub full_screen: bool,
    pub hover: Option<Key>,
    pub press: Option<Press>,
    pub drag: Option<Drag>,
    pub poof: Option<Poof>,
    pub resize: Option<Resize>,
    pub menu_open: bool,
    pub drop_hover: Option<Key>,
    bounces: HashMap<AppId, Bouncing>,
    attention: AttentionLimiter,
    thumbs: HashMap<u64, isize>,
    pub launch_focus: Option<(AppId, u64)>,
    last_frame: Instant,
    animating: bool,
    polling: bool,
    reserved: Option<(String, Edge, i32)>,
    controller: HWND,
    tick_count: u64,
    last_model: Option<(Vec<Key>, Vec<bool>)>,
    /// Magnification amount 0–1, smoothed (DK-12).
    pub mag: Smoother,
    /// Pointer position along the axis (icon-window pixels) while over the Dock.
    pub pointer_along: Option<f32>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` with the Dock state unless it is borrowed further up the stack.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn start(l10n: Localizer, controller: HWND, icon_msg: u32) -> Result<()> {
    let mut g = Graphics::new()?;
    g.fonts.set_locale(l10n.locale().tag());
    // SAFETY: device context for uploading icon bitmaps; same device as the surfaces.
    let res = unsafe {
        g.d2d_device
            .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
    };
    let settings = mindoms_common::settings::load(&paths::settings_file());
    let (mut pinned, err) = PinnedList::load(&paths::pinned_file());
    if let Some(e) = err {
        tracing::warn!("{e}");
    }
    if !pinned.imported {
        // APP-04: first run imports the taskbar's pins.
        pinned.apps = launch::import_taskbar_pins();
        pinned.imported = true;
        tracing::info!("imported {} taskbar pins", pinned.apps.len());
        if let Err(e) = pinned.save(&paths::pinned_file()) {
            tracing::error!("cannot save pinned list: {e}");
        }
    }
    let app = App {
        g,
        res,
        icons: Icons::start(controller, icon_msg),
        l10n,
        settings,
        dark: false,
        pinned,
        list: AppList::default(),
        apps: Vec::new(),
        exes: HashMap::new(),
        minimized: Vec::new(),
        trash_empty: protect::recycle_bin_is_empty(),
        downloads: launch::downloads_folder(),
        slots: Vec::new(),
        wins: None,
        geo: None,
        hide: AutoHideState::default(),
        full_screen: false,
        hover: None,
        press: None,
        drag: None,
        poof: None,
        resize: None,
        menu_open: false,
        drop_hover: None,
        bounces: HashMap::new(),
        attention: AttentionLimiter::default(),
        thumbs: HashMap::new(),
        launch_focus: None,
        last_frame: Instant::now(),
        animating: false,
        polling: false,
        reserved: None,
        controller,
        tick_count: 0,
        last_model: None,
        mag: Smoother::new(0.0, tokens::MOTION_DOCK_MAGNIFY.value / 1000.0),
        pointer_along: None,
    };
    APP.with(|a| *a.borrow_mut() = Some(app));
    with(|a| -> Result<()> {
        a.dark = a.compute_dark();
        a.create_windows()?;
        a.refresh();
        a.relayout();
        // SAFETY: timer on our own window.
        unsafe {
            SetTimer(Some(controller), TIMER_TICK, 1000, None);
        }
        Ok(())
    })
    .unwrap_or(Ok(()))
}

fn metrics() -> DockMetrics {
    DockMetrics::default()
}

fn exstyle_excluded(h: HWND) -> bool {
    // SAFETY: style read.
    let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
    ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0
        || (ex & WS_EX_LAYERED.0 != 0 && ex & WS_EX_TRANSPARENT.0 != 0)
}

impl App {
    fn compute_dark(&self) -> bool {
        match self.settings.dock.background_color {
            DockColor::Light => false,
            DockColor::Dark => true,
            DockColor::Auto | DockColor::Accent => theme::is_dark(self.settings.general.appearance),
        }
    }

    fn glass(&self) -> GlassParams {
        let opacity = self
            .settings
            .dock
            .background_opacity
            .unwrap_or(self.settings.general.glass_opacity);
        GlassParams::for_theme(self.dark, opacity)
    }

    pub fn file_manager_name(&self) -> String {
        self.l10n.format("file-manager", None)
    }

    // ---- Windows ------------------------------------------------------------------------

    fn create_windows(&mut self) -> Result<()> {
        let bg = window::create_shell_window(BG_CLASS, 0, 0, 1, 1)?;
        let thumb = window::create_shell_window(THUMB_CLASS, 0, 0, 1, 1)?;
        let icon = window::create_shell_window(ICON_CLASS, 0, 0, 1, 1)?;
        let zone = create_zone_window()?;
        let poof = window::create_shell_window(POOF_CLASS, 0, 0, 1, 1)?;
        window::make_click_through(thumb);
        window::make_click_through(icon);
        window::make_click_through(poof);
        let bg_layer = Layer::new(&self.g, bg)?;
        bg_layer.set_glass(&self.g, Some(self.glass()), 0.0)?;
        let layer = Layer::new(&self.g, icon)?;
        layer.set_glass(&self.g, None, 0.0)?;
        let poof_layer = Layer::new(&self.g, poof)?;
        poof_layer.set_glass(&self.g, None, 0.0)?;
        crate::drop::register(bg);
        crate::drop::register(zone);
        self.wins = Some(Wins {
            bg,
            zone,
            zone_rect: None,
            thumb,
            icon,
            bg_layer,
            layer,
            poof,
            poof_layer,
            placed: None,
        });
        Ok(())
    }

    pub fn theme_changed(&mut self) {
        let dark = self.compute_dark();
        if dark != self.dark {
            self.dark = dark;
            if let Some(w) = &self.wins {
                let _ = w.bg_layer.set_glass(&self.g, Some(self.glass()), 0.0);
            }
            self.relayout();
        }
    }

    pub fn reload_settings(&mut self) {
        let old = self.settings.clone();
        self.settings = mindoms_common::settings::load(&paths::settings_file());
        if old.dock.position != self.settings.dock.position {
            // DK-64: a position change cancels drags and resizes without saving.
            self.drag = None;
            self.resize = None;
            self.press = None;
        }
        if old.general.language != self.settings.general.language {
            tracing::info!("language changed; takes effect after the Dock restarts");
        }
        self.dark = !self.compute_dark();
        self.theme_changed();
        if old.general.glass_opacity != self.settings.general.glass_opacity
            || old.dock.background_opacity != self.settings.dock.background_opacity
        {
            if let Some(w) = &self.wins {
                let _ = w.bg_layer.set_glass(&self.g, Some(self.glass()), 0.0);
            }
        }
        self.refresh();
        self.relayout();
    }

    pub fn set_full_screen(&mut self, monitor: &str, on: bool) {
        if self
            .geo
            .as_ref()
            .is_some_and(|g| g.device.eq_ignore_ascii_case(monitor))
        {
            self.full_screen = on;
            self.relayout();
        }
    }

    pub fn displays_changed(&mut self) {
        self.relayout();
    }

    // ---- Model --------------------------------------------------------------------------

    /// Rebuild the app list and slots from the pinned list and the current windows.
    pub fn refresh(&mut self) {
        let now = now_ms();
        let fm = self.file_manager_name();
        let idents: Vec<PinnedIdentity<'_>> = self
            .pinned
            .apps
            .iter()
            .map(|p| PinnedIdentity {
                id: &p.id,
                exe: p.exe.as_deref(),
            })
            .collect();
        let mut running: Vec<RunningApp> = Vec::new();
        let mut exes: HashMap<AppId, String> = HashMap::new();
        let mut minimized_now: Vec<u64> = Vec::new();
        for (id, wins) in apps::windows_by_app() {
            let exe = wins.first().and_then(|&h| exe_of(h));
            let id = match merge_with_pinned(&id, exe.as_deref(), &idents) {
                Some(i) => self.pinned.apps[i].id.clone(),
                None => id,
            };
            for &h in &wins {
                if is_minimized(h) && !apps::is_hidden(h) && !self.settings.dock.minimize_to_app {
                    minimized_now.push(hwnd_id(h));
                }
            }
            let ids: Vec<u64> = wins.iter().map(|&h| hwnd_id(h)).collect();
            if let Some(e) = &exe {
                exes.entry(id.clone()).or_insert_with(|| e.clone());
            }
            match running.iter_mut().find(|r| r.id == id) {
                Some(r) => r.windows.extend(ids),
                None => running.push(RunningApp {
                    name: apps::display_name(&id, exe.as_deref(), &fm),
                    id,
                    exe,
                    windows: ids,
                }),
            }
        }
        drop(idents);
        let pinned: Vec<(AppId, String)> = self
            .pinned
            .apps
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let mut entries = self.list.build(&pinned, &running, now);
        if let Some(fm_entry) = entries.first_mut() {
            fm_entry.name = fm.clone();
        }
        // Launch bounces end once a window shows (DK-14).
        for e in &entries {
            if !e.windows.is_empty() {
                if let Some(Bouncing::Launch(b)) = self.bounces.get_mut(&e.id) {
                    b.window_appeared(now);
                }
            }
        }
        self.apps = entries;
        self.exes = exes;
        // Minimized slots keep their order; new ones go last (DK-50).
        self.minimized.retain(|w| minimized_now.contains(w));
        for w in minimized_now {
            if !self.minimized.contains(&w) {
                self.minimized.push(w);
            }
        }
        self.pinned
            .folders
            .retain(|f| std::path::Path::new(&f.path).exists());
        self.rebuild_slots();
    }

    /// The key order to show, taking a drag into account (DK-30).
    fn display_keys(&self) -> Vec<Key> {
        let ids: Vec<AppId> = self.apps.iter().map(|a| a.id.clone()).collect();
        let folders: Vec<String> = self.pinned.folders.iter().map(|f| f.path.clone()).collect();
        let d = &self.settings.dock;
        let items = item_order(
            &ids,
            d.launcher,
            d.separator,
            d.downloads && self.downloads.is_some(),
            &folders,
            &self.minimized,
        );
        let mut keys: Vec<Key> = items.iter().map(Key::from).collect();
        if let Some(drag) = &self.drag {
            if let Some(cursor_result) = self.drag_result(drag) {
                let k = Key::App(drag.id.clone());
                use mindoms_core::dock::drag::DropResult;
                match cursor_result {
                    DropResult::Reorder(i) | DropResult::Pin(i) => {
                        keys.retain(|x| x != &k);
                        let at = self.pinned_start_index(&keys) + i;
                        keys.insert(at.min(keys.len()), k);
                    }
                    DropResult::Remove => keys.retain(|x| x != &k),
                    DropResult::Nothing => {}
                }
            }
        }
        keys
    }

    /// Index in `keys` where the pinned apps begin (after the file manager and launcher).
    fn pinned_start_index(&self, keys: &[Key]) -> usize {
        keys.iter()
            .position(|k| !matches!(k, Key::App(AppId::FileManager) | Key::Launcher))
            .unwrap_or(keys.len())
    }

    pub fn rebuild_slots(&mut self) {
        let keys = self.display_keys();
        let model = (
            keys.clone(),
            self.apps
                .iter()
                .map(|a| a.is_running() || a.launching)
                .collect::<Vec<_>>(),
        );
        if self
            .slots
            .iter()
            .all(|s| s.target > 0.0 && s.present >= 1.0)
            && self.last_model.as_ref() == Some(&model)
            && self.geo.is_some()
        {
            // Nothing changed: no relayout and no redraw while idle (DK-70).
            return;
        }
        self.last_model = Some(model);
        self.slots = merge_slots(&self.slots, &keys);
        // Drop thumbnails of windows that are no longer minimized once their slot is gone.
        self.animate_start();
        self.relayout();
    }

    pub fn entry(&self, id: &AppId) -> Option<&AppEntry> {
        self.apps.iter().find(|a| &a.id == id)
    }

    pub fn icon_source(&self, key: &Key) -> Option<String> {
        Some(match key {
            Key::App(id) => {
                let p = self.pinned.apps.iter().find(|p| &p.id == id);
                launch::icon_source(
                    id,
                    p.map(|p| p.target.as_str()),
                    p.and_then(|p| p.exe.as_deref())
                        .or(self.exes.get(id).map(String::as_str)),
                )
            }
            Key::Downloads => DOWNLOADS.into(),
            Key::Folder(f) => f.clone(),
            Key::Trash => RECYCLE_BIN.into(),
            Key::Min(w) => {
                let id = app_id_of(hwnd_from_id(*w))?;
                launch::icon_source(&id, None, exe_of(hwnd_from_id(*w)).as_deref())
            }
            Key::Launcher | Key::Separator => return None,
        })
    }

    pub fn label(&self, key: &Key) -> String {
        match key {
            Key::App(id) => self
                .entry(id)
                .map(|e| e.name.clone())
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    self.pinned
                        .apps
                        .iter()
                        .find(|p| &p.id == id)
                        .map(|p| p.name.clone())
                })
                .unwrap_or_default(),
            Key::Launcher => self.l10n.format("dock-launcher", None),
            Key::Downloads => self.l10n.format("dock-downloads", None),
            Key::Trash => self.l10n.format("dock-trash", None),
            Key::Folder(f) => self
                .pinned
                .folders
                .iter()
                .find(|x| &x.path == f)
                .map(|x| x.name.clone())
                .unwrap_or_else(|| f.clone()),
            Key::Min(w) => title(hwnd_from_id(*w)),
            Key::Separator => String::new(),
        }
    }

    // ---- Timers and events ----------------------------------------------------------------

    pub fn tick(&mut self) {
        self.tick_count += 1;
        if self.tick_count.is_multiple_of(2) {
            let empty = protect::recycle_bin_is_empty();
            if empty != self.trash_empty {
                self.trash_empty = empty;
                self.icons.forget(RECYCLE_BIN);
                self.redraw();
            }
        }
        if self.drag.is_none() && self.press.is_none() {
            self.refresh();
        }
    }

    pub fn icons_ready(&mut self) {
        if self.icons.collect(&self.res) {
            self.redraw();
        }
    }

    /// An app asked for attention (DK-14).
    pub fn flash(&mut self, h: HWND) {
        let Some(id) = app_id_of(h) else { return };
        let exe = exe_of(h);
        let idents: Vec<PinnedIdentity<'_>> = self
            .pinned
            .apps
            .iter()
            .map(|p| PinnedIdentity {
                id: &p.id,
                exe: p.exe.as_deref(),
            })
            .collect();
        let id = match merge_with_pinned(&id, exe.as_deref(), &idents) {
            Some(i) => self.pinned.apps[i].id.clone(),
            None => id,
        };
        let now = now_ms();
        if self.entry(&id).is_some()
            && !self.bounces.contains_key(&id)
            && self
                .attention
                .allow(&id, now, self.settings.dock.notify_bounce)
        {
            self.bounces
                .insert(id, Bouncing::Once(Bounce::attention(now)));
            self.animate_start();
        }
    }

    pub fn note_launch(&mut self, id: &AppId) {
        let now = now_ms();
        self.list.note_launch(id.clone(), now);
        self.launch_focus = Some((id.clone(), now));
        if self.settings.dock.launch_bounce {
            self.bounces
                .insert(id.clone(), Bouncing::Launch(LaunchBounce::new(now)));
        }
        self.refresh();
    }

    pub fn save_pinned(&self) {
        if let Err(e) = self.pinned.save(&paths::pinned_file()) {
            tracing::error!("cannot save pinned list: {e}");
        }
    }

    pub fn set(&mut self, key: &str, value: &str) {
        ipc::send(
            SHELL_CLASS,
            &Message::Set {
                key: key.into(),
                value: value.into(),
            },
            1000,
        );
        if let Ok(s) = mindoms_common::settings::apply_set(&self.settings, key, value) {
            self.settings = s;
        }
        self.reload_local();
    }

    /// Apply settings changed in memory.
    fn reload_local(&mut self) {
        self.dark = !self.compute_dark();
        self.theme_changed();
        self.rebuild_slots();
        self.relayout();
    }

    /// Start frame-by-frame updates (DK-70: only while something moves).
    pub fn animate_start(&mut self) {
        if !self.animating {
            self.animating = true;
            self.last_frame = Instant::now();
            // SAFETY: timer on our own window.
            unsafe {
                SetTimer(Some(self.controller), TIMER_FRAME, 8, None);
            }
        }
    }

    fn set_polling(&mut self, on: bool) {
        if on == self.polling {
            return;
        }
        self.polling = on;
        // SAFETY: timer on our own window.
        unsafe {
            if on {
                SetTimer(
                    Some(self.controller),
                    TIMER_POLL,
                    mindoms_core::dock::autohide::IDLE_POLL_MS as u32,
                    None,
                );
            } else {
                let _ = KillTimer(Some(self.controller), TIMER_POLL);
            }
        }
    }

    /// One animation frame or idle poll.
    /// Start the removal cloud where `id` was dropped (DK-30b).
    pub fn start_poof(&mut self, at: Point, id: &AppId) {
        let Some(geo) = self.geo.clone() else { return };
        let icon_px = geo.icon.round() as i32;
        let icon = self
            .icon_source(&Key::App(id.clone()))
            .and_then(|s| self.icons.get(&s, icon_px).cloned());
        let side = icon_px * 2;
        let rect = Rect::new(
            at.x - side / 2,
            at.y - side / 2,
            at.x + side / 2,
            at.y + side / 2,
        );
        let Some(w) = self.wins.as_mut() else { return };
        w.poof_layer.scale = geo.dpi as f32 / 96.0;
        let _ = w.poof_layer.resize(side, side);
        // SAFETY: our own window.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                w.poof,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                side,
                side,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.poof = Some(Poof {
            start: Instant::now(),
            rect,
            icon,
        });
        self.animate_start();
    }

    /// Draw the next frame of the removal cloud; false once it has finished.
    fn step_poof(&mut self) -> bool {
        use mindoms_core::dock::poof;
        let Some(p) = &self.poof else { return false };
        let t = p.start.elapsed().as_secs_f32() * 1000.0 / tokens::MOTION_DOCK_POOF.value;
        let Some(w) = &self.wins else { return false };
        if t >= 1.0 {
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(w.poof, SW_HIDE);
            }
            self.poof = None;
            return false;
        }
        let scale = w.poof_layer.scale;
        let side = p.rect.width() as f32 / scale;
        let unit = side / 2.0;
        let (c, cy) = (side / 2.0, side / 2.0);
        let (icon_scale, icon_alpha) = poof::icon_at(t);
        let puffs = poof::puffs_at(t);
        let _ = w.poof_layer.draw(|ctx| {
            if let Some(b) = &p.icon {
                let s = unit * icon_scale;
                paint::bitmap(
                    ctx,
                    b,
                    RectF::new(c - s / 2.0, cy - s / 2.0, s, s),
                    icon_alpha,
                )?;
            }
            // A faint edge first, then the cloud itself, so it reads on light and dark.
            for q in &puffs {
                paint::fill_circle(
                    ctx,
                    c + q.dx * unit,
                    cy + q.dy * unit,
                    q.radius * unit * 1.08,
                    Color::rgba(0.0, 0.0, 0.0, 0.10 * q.alpha),
                )?;
            }
            for q in &puffs {
                paint::fill_circle(
                    ctx,
                    c + q.dx * unit,
                    cy + q.dy * unit,
                    q.radius * unit,
                    Color::rgba(0.97, 0.97, 0.98, q.alpha),
                )?;
            }
            Ok(())
        });
        true
    }

    pub fn frame(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let mut moving = false;

        let step = dt * 1000.0 / tokens::MOTION_DOCK_ITEM.value;
        for s in &mut self.slots {
            if s.present < s.target {
                s.present = (s.present + step).min(s.target);
                moving = true;
            } else if s.present > s.target {
                s.present = (s.present - step).max(s.target);
                moving = true;
            }
        }
        let before = self.slots.len();
        self.slots.retain(|s| s.present > 0.0 || s.target > 0.0);
        if self.slots.len() != before {
            self.sync_thumbnails();
        }

        let ms = now_ms();
        self.bounces.retain(|_, b| match b {
            Bouncing::Launch(l) => l.offset(ms).is_some(),
            Bouncing::Once(o) => o.offset(ms).is_some(),
        });
        moving |= !self.bounces.is_empty();
        moving |= self.drag.is_some() || self.resize.is_some();

        let want_mag = self.settings.dock.magnification
            && self.pointer_along.is_some()
            && self.drag.is_none()
            && self.resize.is_none()
            && !self.menu_open;
        moving |= self.mag.step(if want_mag { 1.0 } else { 0.0 }, dt);

        let hiding = self.update_autohide(dt * 1000.0);
        moving |= hiding;

        moving |= self.relayout_positions(dt);
        self.relayout();
        moving |= self.step_poof();

        if !moving {
            self.animating = false;
            // SAFETY: our own timer.
            unsafe {
                let _ = KillTimer(Some(self.controller), TIMER_FRAME);
            }
        }
        let poll = matches!(
            self.settings.dock.autohide,
            AutoHide::Always | AutoHide::Smart
        ) && !self.animating;
        self.set_polling(poll);
    }

    /// Idle check for auto-hide (DK-62: every 100 ms while at rest).
    pub fn poll(&mut self) {
        if self.update_autohide(0.0) {
            self.animate_start();
        }
    }

    fn smart_overlaps(&self, area: Rect) -> bool {
        // SAFETY: plain query.
        let fg = unsafe { GetForegroundWindow() };
        let desktop = fg.is_invalid()
            || is_shell_window(fg)
            || mindoms_common::windows_info::is_mindoms_process(pid_of(fg));
        let to_candidate = |h: HWND| Candidate {
            frame: frame_bounds(h),
            visible: is_visible(h),
            minimized: is_minimized(h),
            cloaked: is_cloaked(h),
            excluded_style: exstyle_excluded(h),
        };
        if desktop {
            let recent: Option<Vec<Candidate>> = self
                .launch_focus
                .as_ref()
                .filter(|(_, t)| now_ms().saturating_sub(*t) < LAUNCH_FOCUS_GRACE_MS)
                .map(|(id, _)| {
                    apps::windows_of(id)
                        .into_iter()
                        .take(1)
                        .map(to_candidate)
                        .collect()
                });
            return smart_hide::overlaps(area, Foreground::DesktopOrShell, &[], recent.as_deref());
        }
        let pid = pid_of(fg);
        let mut cands: Vec<Candidate> = vec![to_candidate(fg)];
        for h in mindoms_common::windows_info::app_windows() {
            if h != fg && pid_of(h) == pid {
                cands.push(to_candidate(h));
            }
        }
        smart_hide::overlaps(area, Foreground::App, &cands, None)
    }

    /// Advance auto-hide; returns whether it is animating.
    fn update_autohide(&mut self, dt_ms: f32) -> bool {
        let Some(geo) = self.geo.clone() else {
            return false;
        };
        let mode = self.settings.dock.autohide;
        let mut p = POINT::default();
        // SAFETY: out pointer.
        let _ = unsafe { GetCursorPos(&mut p) };
        let thickness = match geo.position {
            DockPosition::Bottom => geo.bg.height(),
            _ => geo.bg.width(),
        };
        let inputs = HideInputs {
            mode,
            cursor: Point::new(p.x, p.y),
            monitor: geo.monitor,
            edge: geo.edge(),
            keep_distance_px: thickness
                + pt_to_px(self.settings.dock.effective_edge_offset() + 30.0, geo.dpi),
            pressed: self.press.is_some(),
            window_overlaps: mode == AutoHide::Smart && self.smart_overlaps(geo.bg),
            busy: self.menu_open || self.drag.is_some() || self.resize.is_some(),
        };
        let before = self.hide;
        let moving = self.hide.tick(&inputs, dt_ms);
        if dt_ms == 0.0 {
            // Idle poll: only report whether a change is wanted.
            let target = if self.hide.target_shown { 1.0 } else { 0.0 };
            self.hide.progress = before.progress;
            return self.hide.progress != target;
        }
        moving
    }

    // ---- Layout ---------------------------------------------------------------------------

    fn slot_width(key: &Key, icon: f32, m: &DockMetrics) -> f32 {
        match key {
            Key::Separator => icon * m.separator_ratio,
            _ => icon,
        }
    }

    fn compute_geo(&self) -> Option<Geo> {
        let mon = dock_monitor(self.settings.dock.monitor.as_deref())?;
        let d = &self.settings.dock;
        let m = metrics();
        let dpi = mon.dpi;
        let menubar_bottom = if mon.primary {
            mon.rect.top + pt_to_px(tokens::MENU_BAR_HEIGHT.value, dpi)
        } else {
            mon.rect.top
        };
        let present: Vec<&Slot> = self.slots.iter().filter(|s| s.target > 0.0).collect();
        let seps = present.iter().filter(|s| s.key == Key::Separator).count();
        let configured = self.resize.as_ref().map_or(d.icon_size, |r| r.icon);
        let avail = dl::available_length_pt(mon.rect, menubar_bottom, d.position, dpi);
        let icon_pt = dl::fitted_icon_size(present.len(), seps, configured, d.spacing, avail, &m);
        let scale = dpi as f32 / 96.0;
        let icon = icon_pt * scale;
        let pad = icon * m.padding_ratio;
        let gap = d.spacing * scale;
        let thickness_pt = dl::thickness(icon_pt, &m);
        let bg_for = |scales: &[f32]| {
            // Length from the animated slot widths (DK-13) and magnification (DK-12).
            let mut len = 2.0 * pad;
            for (i, s) in self.slots.iter().enumerate() {
                len += s.present * Self::slot_width(&s.key, icon, &m) * scales[i];
                if i > 0 {
                    len += s.present * gap;
                }
            }
            dl::background_rect(
                mon.rect,
                menubar_bottom,
                d.position,
                px_to_pt(len.round() as i32, dpi),
                thickness_pt,
                d.effective_edge_offset(),
                dpi,
            )
        };
        let ones = vec![1.0; self.slots.len()];
        let base = bg_for(&ones);
        let magnified_px = d.magnified_size.max(icon_pt) * scale;
        let scales = match self.pointer_along {
            Some(p) if self.mag.value > 0.001 && magnified_px > icon => {
                // Distances use the unmagnified layout, so the icon under the pointer does
                // not move away from it as its neighbours grow.
                let base_geo_start = match d.position {
                    DockPosition::Bottom => (base.left - mon.rect.left) as f32,
                    _ => (base.top - mon.rect.top) as f32,
                };
                let centres = centres_for(&self.slots, base_geo_start + pad, icon, gap, &ones);
                let pitch = icon + gap;
                let radius = tokens::DOCK_MAGNIFY_RADIUS.value;
                let max = magnified_px / icon;
                centres
                    .iter()
                    .zip(&self.slots)
                    .map(|(c, s)| {
                        if s.key == Key::Separator {
                            return 1.0;
                        }
                        let k = magnify::scale_at((p - c) / pitch, radius, max);
                        1.0 + (k - 1.0) * self.mag.value
                    })
                    .collect()
            }
            _ => ones.clone(),
        };
        let bg = if scales == ones {
            base
        } else {
            bg_for(&scales)
        };
        let head_icon = if d.magnification {
            (icon * 1.5).max(magnified_px * 1.08)
        } else {
            icon * 1.5
        };
        let label_room = pt_to_px(tokens::DOCK_LABEL_MAX_WIDTH.value + 24.0, dpi);
        let win = match d.position {
            DockPosition::Bottom => {
                let head = head_icon as i32 + pt_to_px(44.0, dpi);
                Rect::new(
                    mon.rect.left,
                    bg.top - head,
                    mon.rect.right,
                    mon.rect.bottom,
                )
            }
            DockPosition::Left => Rect::new(
                mon.rect.left,
                mon.rect.top,
                bg.right + head_icon as i32 + label_room,
                mon.rect.bottom,
            ),
            DockPosition::Right => Rect::new(
                bg.left - head_icon as i32 - label_room,
                mon.rect.top,
                mon.rect.right,
                mon.rect.bottom,
            ),
        };
        Some(Geo {
            monitor: mon.rect,
            device: mon.device,
            dpi,
            position: d.position,
            icon_pt,
            icon,
            pad,
            gap,
            bg,
            win,
            scales,
        })
    }

    /// Target centres of the slots along the axis (icon-window pixels).
    fn target_centres(&self, geo: &Geo) -> Vec<f32> {
        let (start, _) = geo.local(Point::new(geo.bg.left, geo.bg.top));
        centres_for(&self.slots, start + geo.pad, geo.icon, geo.gap, &geo.scales)
    }

    /// Move slot positions toward their targets. Returns whether any still moves.
    fn relayout_positions(&mut self, dt: f32) -> bool {
        let Some(geo) = self.compute_geo() else {
            return false;
        };
        let targets = self.target_centres(&geo);
        let mut moving = false;
        // While magnifying, slots follow the pointer at once (DK-12b: no lag, no jumps).
        let snap = self.mag.value > 0.001;
        for (s, t) in self.slots.iter_mut().zip(targets) {
            match &mut s.pos {
                Some(p) if snap => p.value = t,
                Some(p) => moving |= p.step(t, dt),
                None => s.pos = Some(Smoother::new(t, 0.25)),
            }
        }
        moving
    }

    /// Recompute geometry, place the windows, reserve space and redraw.
    pub fn relayout(&mut self) {
        let Some(geo) = self.compute_geo() else {
            return;
        };
        let targets = self.target_centres(&geo);
        for (s, t) in self.slots.iter_mut().zip(targets) {
            if s.pos.is_none() {
                s.pos = Some(Smoother::new(t, 0.25));
            }
        }
        self.reserve(&geo);
        self.geo = Some(geo);
        self.place_windows();
        self.place_zone();
        self.redraw();
    }

    /// The magnified area as screen coordinates, while magnification may be active.
    pub fn zone_rect(&self) -> Option<Rect> {
        let geo = self.geo.as_ref()?;
        if !self.settings.dock.magnification || self.pointer_along.is_none() || !self.shown() {
            return None;
        }
        let (dx, dy) = self.hide_offset(geo);
        let bg = geo.bg.offset(dx, dy);
        let extra = (self.settings.dock.magnified_size.max(geo.icon_pt) * geo.dpi as f32 / 96.0
            - geo.icon)
            .max(0.0) as i32;
        Some(match geo.position {
            DockPosition::Bottom => Rect::new(bg.left, bg.top - extra, bg.right, bg.bottom),
            DockPosition::Left => Rect::new(bg.left, bg.top, bg.right + extra, bg.bottom),
            DockPosition::Right => Rect::new(bg.left - extra, bg.top, bg.right, bg.bottom),
        })
    }

    fn place_zone(&mut self) {
        let want = self.zone_rect();
        let Some(w) = self.wins.as_mut() else { return };
        if w.zone_rect == want {
            return;
        }
        // SAFETY: our own window.
        unsafe {
            match want {
                Some(r) => {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                        w.zone,
                        Some(HWND_TOPMOST),
                        r.left,
                        r.top,
                        r.width(),
                        r.height(),
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                None => {
                    let _ = ShowWindow(w.zone, SW_HIDE);
                }
            }
        }
        w.zone_rect = want;
    }

    /// Whether a screen point is over the Dock's input area (background or magnified zone).
    pub fn over_dock(&self, p: Point) -> bool {
        let Some(w) = &self.wins else { return false };
        w.placed.is_some_and(|(bg, _)| bg.contains(p)) || w.zone_rect.is_some_and(|z| z.contains(p))
    }

    fn reserve(&mut self, geo: &Geo) {
        let px = if self.settings.dock.autohide == AutoHide::Off {
            dl::reserved_px(&self.settings.dock, geo.icon_pt, geo.dpi, &metrics())
        } else {
            0
        };
        let r = (geo.device.clone(), geo.edge(), px);
        if self.reserved.as_ref() != Some(&r) {
            // Release the old edge or monitor first.
            if let Some((dev, edge, _)) = self.reserved.take() {
                if dev != r.0 || edge != r.1 {
                    ipc::send(
                        SHELL_CLASS,
                        &Message::Reserve {
                            component: STEM.into(),
                            monitor: dev,
                            edge,
                            px: 0,
                        },
                        500,
                    );
                }
            }
            ipc::send(
                SHELL_CLASS,
                &Message::Reserve {
                    component: STEM.into(),
                    monitor: r.0.clone(),
                    edge: r.1,
                    px: r.2,
                },
                500,
            );
            self.reserved = Some(r);
        }
    }

    /// Offset toward the screen edge for auto-hide, in pixels.
    fn hide_offset(&self, geo: &Geo) -> (i32, i32) {
        let thickness = match geo.position {
            DockPosition::Bottom => geo.bg.height(),
            _ => geo.bg.width(),
        };
        let dist = thickness + pt_to_px(self.settings.dock.effective_edge_offset(), geo.dpi) + 2;
        let off = ((1.0 - self.hide.visible_fraction()) * dist as f32).round() as i32;
        match geo.position {
            DockPosition::Bottom => (0, off),
            DockPosition::Left => (-off, 0),
            DockPosition::Right => (off, 0),
        }
    }

    fn shown(&self) -> bool {
        !self.full_screen
            && self.settings.dock.autohide != AutoHide::Never
            && self.hide.progress > 0.0
    }

    fn place_windows(&mut self) {
        let Some(geo) = self.geo.clone() else { return };
        let (dx, dy) = self.hide_offset(&geo);
        let bg = geo.bg.offset(dx, dy);
        let win = geo.win.offset(dx, dy);
        let shown = self.shown();
        let g = &self.g;
        let Some(w) = self.wins.as_mut() else { return };
        if !shown {
            if w.placed.is_some() {
                // SAFETY: our own windows.
                unsafe {
                    let _ = ShowWindow(w.bg, SW_HIDE);
                    let _ = ShowWindow(w.thumb, SW_HIDE);
                    let _ = ShowWindow(w.icon, SW_HIDE);
                }
                w.placed = None;
            }
            return;
        }
        if w.placed == Some((bg, win)) {
            return;
        }
        let scale = geo.dpi as f32 / 96.0;
        w.bg_layer.scale = scale;
        w.layer.scale = scale;
        let _ = w.bg_layer.resize(bg.width(), bg.height());
        let thickness = bg.height().min(bg.width()) as f32;
        let ratio = self
            .settings
            .dock
            .corner_radius
            .map_or(tokens::DOCK_CORNER_RATIO.value, |r| r / 2.0);
        let _ = w.bg_layer.set_corner_radius(g, thickness * ratio);
        let _ = w.layer.resize(win.width(), win.height());
        // Z-order: icons on top, thumbnails, then the background (DK-01).
        // SAFETY: our own windows; one deferred batch so they move in the same frame (DK-02).
        unsafe {
            if let Ok(dwp) = BeginDeferWindowPos(3) {
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let dwp = DeferWindowPos(
                    dwp,
                    w.icon,
                    Some(HWND_TOPMOST),
                    win.left,
                    win.top,
                    win.width(),
                    win.height(),
                    flags,
                )
                .unwrap_or(dwp);
                let dwp = DeferWindowPos(
                    dwp,
                    w.thumb,
                    Some(w.icon),
                    win.left,
                    win.top,
                    win.width(),
                    win.height(),
                    flags,
                )
                .unwrap_or(dwp);
                let dwp = DeferWindowPos(
                    dwp,
                    w.bg,
                    Some(w.thumb),
                    bg.left,
                    bg.top,
                    bg.width(),
                    bg.height(),
                    flags,
                )
                .unwrap_or(dwp);
                let _ = EndDeferWindowPos(dwp);
            }
        }
        w.placed = Some((bg, win));
        self.draw_background();
    }

    /// Keep the Dock above other topmost windows, in its own z-order (DK-01).
    pub fn raise(&self) {
        let Some(w) = &self.wins else { return };
        if w.placed.is_none() || self.menu_open {
            return;
        }
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, SWP_NOSIZE};
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
        // SAFETY: our own windows.
        unsafe {
            if let Ok(dwp) = BeginDeferWindowPos(3) {
                let dwp = DeferWindowPos(dwp, w.icon, Some(HWND_TOPMOST), 0, 0, 0, 0, flags)
                    .unwrap_or(dwp);
                let dwp =
                    DeferWindowPos(dwp, w.thumb, Some(w.icon), 0, 0, 0, 0, flags).unwrap_or(dwp);
                let dwp =
                    DeferWindowPos(dwp, w.bg, Some(w.thumb), 0, 0, 0, 0, flags).unwrap_or(dwp);
                let _ = EndDeferWindowPos(dwp);
            }
        }
    }

    // ---- Drawing --------------------------------------------------------------------------

    fn text_color(&self) -> Color {
        let c = tokens::color::LABEL;
        Color::from_rgb(if self.dark { c.dark } else { c.light }, 0.9)
    }

    fn draw_background(&self) {
        let Some(w) = &self.wins else { return };
        let (bw, bh) = w.bg_layer.size();
        let s = w.bg_layer.scale;
        let ratio = self
            .settings
            .dock
            .corner_radius
            .map_or(tokens::DOCK_CORNER_RATIO.value, |r| r / 2.0);
        let r = (bw.min(bh) as f32 * ratio) / s;
        let hl = Color::rgba(1.0, 1.0, 1.0, tokens::GLASS_HIGHLIGHT_ALPHA.value);
        let _ = w.bg_layer.draw(|ctx| {
            paint::stroke_rounded(
                ctx,
                RectF::new(0.0, 0.0, bw as f32 / s, bh as f32 / s),
                r,
                1.0 / s,
                hl,
            )
        });
    }

    /// Bounce offset in icon heights for an app.
    fn bounce(&self, key: &Key) -> f32 {
        let Key::App(id) = key else { return 0.0 };
        let now = now_ms();
        match self.bounces.get(id) {
            Some(Bouncing::Launch(b)) => b.offset(now).unwrap_or(0.0),
            Some(Bouncing::Once(b)) => b.offset(now).unwrap_or(0.0),
            None => 0.0,
        }
    }

    /// Icon box of slot `i` (icon-window pixels): (left, top, size).
    pub fn icon_box(&self, i: usize) -> Option<(f32, f32, f32)> {
        let geo = self.geo.as_ref()?;
        let s = self.slots.get(i)?;
        let c = s.pos.as_ref()?.value;
        let size = geo.icon * s.present * geo.scales.get(i).copied().unwrap_or(1.0);
        let lift = self.bounce(&s.key) * geo.icon;
        let (bl, bt) = (
            (geo.bg.left - geo.win.left) as f32,
            (geo.bg.top - geo.win.top) as f32,
        );
        Some(match geo.position {
            DockPosition::Bottom => (
                c - size / 2.0,
                bt + geo.pad + (geo.icon - size) - lift,
                size,
            ),
            DockPosition::Left => (bl + geo.pad + lift, c - size / 2.0, size),
            DockPosition::Right => (
                bl + geo.pad + (geo.icon - size) - lift,
                c - size / 2.0,
                size,
            ),
        })
    }

    /// Slot index under an icon-window position along the axis.
    pub fn slot_at(&self, along: f32) -> Option<usize> {
        let geo = self.geo.as_ref()?;
        let m = metrics();
        self.slots.iter().enumerate().position(|(i, s)| {
            let Some(c) = s.pos.as_ref().map(|p| p.value) else {
                return false;
            };
            let k = geo.scales.get(i).copied().unwrap_or(1.0);
            let half = (s.present * Self::slot_width(&s.key, geo.icon, &m) * k + geo.gap) / 2.0;
            s.target > 0.0 && along >= c - half && along < c + half
        })
    }

    pub fn redraw(&mut self) {
        let Some(geo) = self.geo.clone() else { return };
        if self.wins.as_ref().is_none_or(|w| w.placed.is_none()) {
            return;
        }
        let scale = geo.dpi as f32 / 96.0;
        // Load icons at the largest size they are drawn at, so magnified icons stay sharp.
        let icon_px = if self.settings.dock.magnification {
            (self.settings.dock.magnified_size.max(geo.icon_pt) * scale).round() as i32
        } else {
            geo.icon.round() as i32
        };
        // Collect what to draw first (icons need `&mut self`).
        struct Item {
            key: Key,
            rect: (f32, f32, f32),
            bmp: Option<ID2D1Bitmap1>,
            badge: Option<ID2D1Bitmap1>,
            running: bool,
            dim: bool,
            hidden: bool,
        }
        let mut items: Vec<Item> = Vec::new();
        for i in 0..self.slots.len() {
            let Some(rect) = self.icon_box(i) else {
                continue;
            };
            let key = self.slots[i].key.clone();
            if self.slots[i].present <= 0.01 {
                continue;
            }
            let src = self.icon_source(&key);
            let (bmp, badge) = match (&key, src) {
                (Key::Min(_), Some(s)) => (None, self.icons.get(&s, icon_px).cloned()),
                (_, Some(s)) => (self.icons.get(&s, icon_px).cloned(), None),
                _ => (None, None),
            };
            let running = match &key {
                Key::App(id) => self
                    .entry(id)
                    .is_some_and(|e| e.is_running() || e.launching),
                _ => false,
            };
            let pressed = self
                .press
                .as_ref()
                .is_some_and(|p| p.key.as_ref() == Some(&key) && !p.right);
            let hidden = self
                .drag
                .as_ref()
                .is_some_and(|d| key == Key::App(d.id.clone()));
            items.push(Item {
                dim: pressed || self.drop_hover.as_ref() == Some(&key),
                key,
                rect,
                bmp,
                badge,
                running,
                hidden,
            });
        }
        let drag_icon = self.drag.clone().and_then(|d| {
            let src = self.icon_source(&Key::App(d.id.clone()))?;
            let b = self.icons.get(&src, icon_px).cloned()?;
            let (a, c) = geo.local(d.cursor);
            Some((b, a, c))
        });
        let label = self
            .hover
            .clone()
            .filter(|_| self.settings.dock.labels && self.drag.is_none() && !self.menu_open)
            .and_then(|k| {
                let i = self.slots.iter().position(|s| s.key == k)?;
                let text = self.label(&k);
                (!text.is_empty()).then_some((i, text))
            });
        let label_rect = label.as_ref().and_then(|(i, _)| self.icon_box(*i));
        self.sync_thumbnails();

        let text_color = self.text_color();
        let ind_color = text_color.with_alpha(tokens::DOCK_INDICATOR_OPACITY.value);
        let sep_color = text_color.with_alpha(0.22);
        let content = tokens::DOCK_ICON_CONTENT_RATIO.value;
        let dark = self.dark;
        let dash = self.settings.dock.indicator_style == IndicatorStyle::Dash;
        let g = &self.g;
        let Some(w) = &self.wins else { return };
        let r = w.layer.draw(|ctx| {
            let d = |v: f32| v / scale;
            for it in &items {
                if it.hidden {
                    continue;
                }
                let (x, y, size) = it.rect;
                match &it.key {
                    Key::Separator => {
                        let (bl, bt) = (
                            (geo.bg.left - geo.win.left) as f32,
                            (geo.bg.top - geo.win.top) as f32,
                        );
                        let inset = geo.pad * 0.9;
                        if geo.horizontal() {
                            let cx = x + size / 2.0;
                            paint::line(
                                ctx,
                                d(cx),
                                d(bt + inset),
                                d(cx),
                                d(bt + geo.bg.height() as f32 - inset),
                                1.0,
                                sep_color,
                            )?;
                        } else {
                            let cy = y + size / 2.0;
                            paint::line(
                                ctx,
                                d(bl + inset),
                                d(cy),
                                d(bl + geo.bg.width() as f32 - inset),
                                d(cy),
                                1.0,
                                sep_color,
                            )?;
                        }
                        continue;
                    }
                    Key::Launcher => draw_launcher(ctx, d(x), d(y), d(size), content, dark)?,
                    Key::Min(_) => {
                        if let Some(b) = &it.badge {
                            let bs = size * 0.4;
                            paint::bitmap(
                                ctx,
                                b,
                                RectF::new(d(x + size - bs), d(y + size - bs), d(bs), d(bs)),
                                1.0,
                            )?;
                        }
                    }
                    _ => {
                        if let Some(b) = &it.bmp {
                            let inner = size * content;
                            let off = (size - inner) / 2.0;
                            paint::bitmap(
                                ctx,
                                b,
                                RectF::new(d(x + off), d(y + off), d(inner), d(inner)),
                                if it.dim { 0.6 } else { 1.0 },
                            )?;
                        }
                    }
                }
                if it.running {
                    let r = tokens::DOCK_INDICATOR_SIZE.value / 2.0 * scale;
                    let off = tokens::DOCK_INDICATOR_OFFSET.value * scale + r;
                    let (bl, br, bb) = (
                        (geo.bg.left - geo.win.left) as f32,
                        (geo.bg.right - geo.win.left) as f32,
                        (geo.bg.bottom - geo.win.top) as f32,
                    );
                    let (cx, cy) = match geo.position {
                        DockPosition::Bottom => (x + size / 2.0, bb - off),
                        DockPosition::Left => (bl + off, y + size / 2.0),
                        DockPosition::Right => (br - off, y + size / 2.0),
                    };
                    if dash {
                        paint::fill_rounded(
                            ctx,
                            RectF::new(d(cx - r * 2.0), d(cy - r * 0.6), d(r * 4.0), d(r * 1.2)),
                            d(r * 0.6),
                            ind_color,
                        )?;
                    } else {
                        paint::fill_circle(ctx, d(cx), d(cy), d(r), ind_color)?;
                    }
                }
            }
            if let Some((b, a, c)) = &drag_icon {
                let size = geo.icon;
                let (x, y) = if geo.horizontal() { (*a, *c) } else { (*c, *a) };
                let inner = size * content;
                paint::bitmap(
                    ctx,
                    b,
                    RectF::new(d(x - inner / 2.0), d(y - inner / 2.0), d(inner), d(inner)),
                    0.85,
                )?;
            }
            if let (Some((_, text)), Some((x, y, size))) = (&label, label_rect) {
                draw_label(ctx, g, &geo, text, d(x), d(y), d(size), dark)?;
            }
            Ok(())
        });
        if let Err(e) = r {
            tracing::warn!("Dock draw failed: {e}");
        }
    }

    /// Register, place and drop DWM thumbnails for minimized windows (DK-50).
    fn sync_thumbnails(&mut self) {
        let Some(geo) = self.geo.clone() else { return };
        let Some(thumb_win) = self.wins.as_ref().map(|w| w.thumb) else {
            return;
        };
        let wanted: Vec<(u64, usize)> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match s.key {
                Key::Min(w) => Some((w, i)),
                _ => None,
            })
            .collect();
        self.thumbs.retain(|w, t| {
            let keep = wanted.iter().any(|(x, _)| x == w) && is_window(hwnd_from_id(*w));
            if !keep {
                // SAFETY: a thumbnail we registered.
                unsafe {
                    let _ = DwmUnregisterThumbnail(*t);
                }
            }
            keep
        });
        for (w, i) in wanted {
            let Some((x, y, size)) = self.icon_box(i) else {
                continue;
            };
            let t = match self.thumbs.get(&w) {
                Some(t) => *t,
                None => {
                    // SAFETY: both windows exist; the source is another process's window.
                    match unsafe { DwmRegisterThumbnail(thumb_win, hwnd_from_id(w)) } {
                        Ok(t) => {
                            self.thumbs.insert(w, t);
                            t
                        }
                        Err(_) => continue,
                    }
                }
            };
            // SAFETY: valid thumbnail.
            let src = unsafe { DwmQueryThumbnailSourceSize(t) }.unwrap_or_default();
            let max = size * 0.92;
            let (sw, sh) = (src.cx.max(1) as f32, src.cy.max(1) as f32);
            let k = (max / sw).min(max / sh);
            let (tw, th) = (sw * k, sh * k);
            let (l, tp) = match geo.position {
                // Bottom-aligned with the icon's bottom edge.
                DockPosition::Bottom => (x + (size - tw) / 2.0, y + size - th),
                _ => (x + (size - tw) / 2.0, y + (size - th) / 2.0),
            };
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION
                    | DWM_TNP_VISIBLE
                    | DWM_TNP_OPACITY
                    | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: l as i32,
                    top: tp as i32,
                    right: (l + tw) as i32,
                    bottom: (tp + th) as i32,
                },
                opacity: 255,
                fVisible: windows::core::BOOL::from(size > 2.0),
                fSourceClientAreaOnly: windows::core::BOOL(0),
                ..Default::default()
            };
            // SAFETY: valid thumbnail and struct.
            unsafe {
                let _ = DwmUpdateThumbnailProperties(t, &props);
            }
        }
    }

    pub fn trash_is_empty(&self) -> bool {
        self.trash_empty
    }

    pub fn controller(&self) -> HWND {
        self.controller
    }
}

/// Slot centres along the axis from `start`, with per-slot scales.
fn centres_for(slots: &[Slot], start: f32, icon: f32, gap: f32, scales: &[f32]) -> Vec<f32> {
    let m = metrics();
    let mut cur = start;
    let mut out = Vec::with_capacity(slots.len());
    for (i, s) in slots.iter().enumerate() {
        if i > 0 {
            cur += s.present * gap;
        }
        let w =
            s.present * App::slot_width(&s.key, icon, &m) * scales.get(i).copied().unwrap_or(1.0);
        out.push(cur + w / 2.0);
        cur += w;
    }
    out
}

/// The launcher entry's own glyph: a tile with a 3 × 3 grid of rounded squares.
fn draw_launcher(
    ctx: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    size: f32,
    content: f32,
    dark: bool,
) -> Result<()> {
    let inner = size * content;
    let off = (size - inner) / 2.0;
    let (tx, ty) = (x + off, y + off);
    let base = if dark {
        Color::rgba(0.30, 0.30, 0.34, 0.95)
    } else {
        Color::rgba(0.93, 0.93, 0.95, 0.95)
    };
    paint::fill_rounded(ctx, RectF::new(tx, ty, inner, inner), inner * 0.225, base)?;
    let cell = inner / 5.0;
    let colours = [
        tokens::color::RED,
        tokens::color::ORANGE,
        tokens::color::YELLOW,
        tokens::color::GREEN,
        tokens::color::TEAL,
        tokens::color::BLUE,
        tokens::color::INDIGO,
        tokens::color::PURPLE,
        tokens::color::PINK,
    ];
    for (i, c) in colours.iter().enumerate() {
        let (cx, cy) = ((i % 3) as f32, (i / 3) as f32);
        let r = RectF::new(
            tx + cell * (0.85 + cx * 1.15),
            ty + cell * (0.85 + cy * 1.15),
            cell * 0.95,
            cell * 0.95,
        );
        paint::fill_rounded(
            ctx,
            r,
            cell * 0.25,
            Color::from_rgb(if dark { c.dark } else { c.light }, 1.0),
        )?;
    }
    Ok(())
}

/// Name label with a small arrow toward the icon (DK-16). Units are DIPs.
#[allow(clippy::too_many_arguments)]
fn draw_label(
    ctx: &ID2D1DeviceContext,
    g: &Graphics,
    geo: &Geo,
    text: &str,
    x: f32,
    y: f32,
    size: f32,
    dark: bool,
) -> Result<()> {
    let style = TextStyle {
        size: tokens::TEXT_BODY_SIZE.value,
        weight: Weight::Regular,
    };
    let max = tokens::DOCK_LABEL_MAX_WIDTH.value;
    let h = 24.0;
    let layout = g.fonts.layout(text, style, max - 20.0, h)?;
    // Ellipsis when too long.
    let (tw, _) = mindoms_ui::text::Fonts::measure(&layout);
    let tw = tw.min(max - 20.0);
    let w = tw + 20.0;
    let (bg, fg) = if dark {
        (
            Color::rgba(0.16, 0.16, 0.17, 0.92),
            Color::rgba(1.0, 1.0, 1.0, 0.92),
        )
    } else {
        (
            Color::rgba(0.97, 0.97, 0.97, 0.94),
            Color::rgba(0.0, 0.0, 0.0, 0.88),
        )
    };
    let arrow = 6.0;
    let gap = 8.0;
    let (lx, ly) = match geo.position {
        DockPosition::Bottom => (x + size / 2.0 - w / 2.0, y - gap - arrow - h),
        DockPosition::Left => (x + size + gap + arrow, y + size / 2.0 - h / 2.0),
        DockPosition::Right => (x - gap - arrow - w, y + size / 2.0 - h / 2.0),
    };
    paint::fill_rounded(ctx, RectF::new(lx, ly, w, h), 6.0, bg)?;
    // Arrow as a small rotated square under the label edge.
    let (ax, ay) = match geo.position {
        DockPosition::Bottom => (x + size / 2.0, ly + h),
        DockPosition::Left => (lx, ly + h / 2.0),
        DockPosition::Right => (lx + w, ly + h / 2.0),
    };
    draw_arrow(ctx, ax, ay, arrow, geo.position, bg)?;
    paint::text(ctx, &layout, lx + 10.0, ly, fg)
}

fn draw_arrow(
    ctx: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    s: f32,
    pos: DockPosition,
    c: Color,
) -> Result<()> {
    // A triangle built from short lines thick enough to fill it.
    let steps = (s * 2.0) as i32;
    for i in 0..steps {
        let t = i as f32 / 2.0;
        let half = s - t;
        match pos {
            DockPosition::Bottom => {
                paint::line(ctx, x - half, y + t, x + half, y + t, 0.6, c)?;
            }
            DockPosition::Left => {
                paint::line(ctx, x - t, y - half, x - t, y + half, 0.6, c)?;
            }
            DockPosition::Right => {
                paint::line(ctx, x + t, y - half, x + t, y + half, 0.6, c)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(n: &str) -> Key {
        Key::Folder(n.into())
    }

    fn keys(v: &[Slot]) -> Vec<(String, f32)> {
        v.iter()
            .map(|s| match &s.key {
                Key::Folder(n) => (n.clone(), s.target),
                _ => (String::new(), s.target),
            })
            .collect()
    }

    // DK-13: a vanished item keeps its place while it shrinks.
    #[test]
    fn merge_keeps_ghosts_in_place() {
        let old = merge_slots(&[], &[k("a"), k("b"), k("c")]);
        let old: Vec<Slot> = old
            .into_iter()
            .map(|s| Slot { present: 1.0, ..s })
            .collect();
        let new = merge_slots(&old, &[k("a"), k("c"), k("d")]);
        assert_eq!(
            keys(&new),
            vec![
                ("a".into(), 1.0),
                ("b".into(), 0.0),
                ("c".into(), 1.0),
                ("d".into(), 1.0)
            ]
        );
        assert_eq!(new[3].present, 0.0);
    }

    #[test]
    fn merge_first_ghost() {
        let old: Vec<Slot> = merge_slots(&[], &[k("a"), k("b")])
            .into_iter()
            .map(|s| Slot { present: 1.0, ..s })
            .collect();
        let new = merge_slots(&old, &[k("b")]);
        assert_eq!(keys(&new), vec![("a".into(), 0.0), ("b".into(), 1.0)]);
    }
}

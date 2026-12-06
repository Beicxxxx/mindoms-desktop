//! Mouse input, menus and actions (DK-20 to DK-32).

use mindoms_common::apps::{self, Activated};
use mindoms_common::win::{hwnd_from_id, WideString};
use mindoms_common::windows_info::{app_id_of, title};
use mindoms_common::{paths, protect};
use mindoms_core::apps::identity::AppId;
use mindoms_core::apps::pinned::{PinnedApp, PinnedFolder};
use mindoms_core::dock::drag::{self, DragSource, DropResult, PinnedRegion};
use mindoms_core::geometry::{pt_to_px, Point};
use mindoms_core::settings::{AutoHide, DockColor, DockPosition};
use mindoms_core::tokens;
use mindoms_ui::popup::{self, Align, Entry};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SendInput, SetCapture, TrackMouseEvent, INPUT, INPUT_0, INPUT_KEYBOARD,
    KEYBDINPUT, KEYEVENTF_KEYUP, TME_LEAVE, TRACKMOUSEEVENT, VK_LWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, LoadCursorW, MessageBoxW, SetCursor, IDC_ARROW, IDC_SIZENS, IDC_SIZEWE,
    IDOK, MB_DEFBUTTON1, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND,
    MB_TOPMOST,
};

use crate::dock::{with, App, Drag, Key, Press, Resize};
use crate::launch::{self, PinUpdate, PinnedOrRunning};

/// A menu action. Every action names its app by identity and looks it up again when run
/// (DK-23: the list may have changed while the menu was open).
#[derive(Debug, Clone)]
pub enum Act {
    Focus(u64),
    Media(AppId, crate::media::Command),
    Open(String),
    ShowIn(String),
    Remove(AppId),
    Keep(AppId),
    Login(AppId, bool),
    Hide(AppId),
    Quit(AppId),
    Launch(AppId),
    NewWindow(AppId),
    OpenTrash,
    EmptyTrash,
    Autohide(AutoHide),
    Magnify(bool),
    Position(DockPosition),
    Color(DockColor),
    Settings,
    RemoveFolder(String),
    Nothing,
}

fn screen_point(h: HWND, lparam: isize) -> Point {
    let x = (lparam & 0xFFFF) as i16 as i32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
    let mut p = POINT { x, y };
    // SAFETY: valid window.
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(h, &mut p);
    }
    Point::new(p.x, p.y)
}

fn send_win_key() {
    let k = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_LWIN,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                ..Default::default()
            },
        },
    };
    // SAFETY: valid input array.
    unsafe {
        SendInput(&[k(false), k(true)], std::mem::size_of::<INPUT>() as i32);
    }
}

fn message(title: &str, body: &str, warn: bool) {
    let t = WideString::new(title);
    let b = WideString::new(body);
    let icon = if warn {
        MB_ICONWARNING
    } else {
        MB_ICONINFORMATION
    };
    // SAFETY: valid strings.
    unsafe {
        MessageBoxW(
            None,
            b.as_pcwstr(),
            t.as_pcwstr(),
            MB_OK | icon | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

fn confirm(title: &str, body: &str) -> bool {
    let t = WideString::new(title);
    let b = WideString::new(body);
    // SAFETY: valid strings.
    unsafe {
        MessageBoxW(
            None,
            b.as_pcwstr(),
            t.as_pcwstr(),
            MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON1 | MB_TOPMOST | MB_SETFOREGROUND,
        ) == IDOK
    }
}

/// Show the result of a recycle request with protected items skipped (DK-40).
pub fn report_skipped(title: String, body: String, skipped: Vec<String>) {
    if skipped.is_empty() {
        return;
    }
    let text = format!("{body}\n\n{}", skipped.join("\n"));
    message(&title, &text, true);
}

impl App {
    fn slot_under(&self, p: Point) -> Option<usize> {
        let geo = self.geo.as_ref()?;
        let (along, _) = geo.local(p);
        self.slot_at(along)
    }

    pub fn key_under(&self, p: Point) -> Option<Key> {
        self.slot_under(p).map(|i| self.slots[i].key.clone())
    }

    /// The pinned region for drag maths (DK-30), without the dragged app's own slot.
    fn pinned_region(&self, dragged: &AppId) -> Option<PinnedRegion> {
        let geo = self.geo.as_ref()?;
        let (bg_start, _) = geo.local(Point::new(geo.bg.left, geo.bg.top));
        let pitch = geo.icon + geo.gap;
        let before = 1 + usize::from(self.settings.dock.launcher);
        let start = bg_start + geo.pad + before as f32 * pitch;
        let n = self.pinned.apps.iter().filter(|a| &a.id != dragged).count();
        let centers: Vec<i32> = (0..n)
            .map(|k| (start + pitch * (k as f32 + 0.5)) as i32)
            .collect();
        Some(PinnedRegion {
            centers,
            start: start as i32,
            end: (start + pitch * n as f32) as i32,
            pitch: pitch as i32,
        })
    }

    pub fn drag_result(&self, d: &Drag) -> Option<DropResult> {
        let geo = self.geo.as_ref()?;
        let region = self.pinned_region(&d.id)?;
        let (along, _) = geo.local(d.cursor);
        let source = match d.pinned_index {
            Some(i) => DragSource::Pinned(i),
            None => DragSource::Running,
        };
        Some(drag::drop_result(
            source,
            &region,
            along as i32,
            geo.off_dock(d.cursor),
            geo.icon as i32,
        ))
    }

    // ---- Mouse ----------------------------------------------------------------------------

    pub fn mouse_move(&mut self, h: HWND, p: Point, left_down: bool) {
        // SAFETY: plain tracking request on our own window.
        unsafe {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut t);
        }
        if let Some(r) = self.resize.as_mut() {
            let geo = self.geo.as_ref();
            let dpi = geo.map_or(96, |g| g.dpi) as f32;
            let inward = match r.position {
                DockPosition::Bottom => r.start.y - p.y,
                DockPosition::Left => p.x - r.start.x,
                DockPosition::Right => r.start.x - p.x,
            };
            r.icon = (r.start_icon + inward as f32 * 96.0 / dpi).clamp(16.0, 128.0);
            self.relayout();
            return;
        }
        if let Some(d) = self.drag.as_mut() {
            d.cursor = p;
            self.rebuild_slots();
            self.animate_start();
            return;
        }
        if left_down {
            if let Some(press) = self.press.clone() {
                let dpi = self.geo.as_ref().map_or(96, |g| g.dpi);
                let threshold = pt_to_px(drag::DRAG_THRESHOLD_PT, dpi);
                let moved = (p.x - press.at.x).abs().max((p.y - press.at.y).abs());
                if moved >= threshold {
                    if let Some(Key::App(id)) = press.key.clone() {
                        if id != AppId::FileManager {
                            let pinned_index = self.pinned.position(&id);
                            self.drag = Some(Drag {
                                id,
                                pinned_index,
                                cursor: p,
                            });
                            self.hover = None;
                            self.rebuild_slots();
                            self.animate_start();
                            return;
                        }
                    }
                }
            }
        }
        if let Some(geo) = self.geo.as_ref() {
            let (along, _) = geo.local(p);
            let was = self.pointer_along.replace(along);
            if self.settings.dock.magnification && was != Some(along) {
                self.animate_start();
            }
        }
        let k = self.key_under(p).filter(|k| *k != Key::Separator);
        if k != self.hover {
            self.hover = k;
            self.redraw();
        }
    }

    pub fn mouse_leave(&mut self) {
        let mut c = POINT::default();
        // SAFETY: out pointer.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut c) };
        if self.over_dock(Point::new(c.x, c.y)) {
            // Moved between the background and the magnified zone.
            return;
        }
        self.pointer_along = None;
        if self.settings.dock.magnification {
            self.animate_start();
        }
        if self.drag.is_none() && self.hover.take().is_some() {
            self.redraw();
        }
    }

    pub fn set_cursor(&self, p: Point) -> bool {
        let over_sep = self.resize.is_some() || self.key_under(p) == Some(Key::Separator);
        let id = match (over_sep, self.settings.dock.position) {
            (false, _) => IDC_ARROW,
            (true, DockPosition::Bottom) => IDC_SIZENS,
            (true, _) => IDC_SIZEWE,
        };
        // SAFETY: system cursor.
        unsafe {
            if let Ok(c) = LoadCursorW(None, id) {
                SetCursor(Some(c));
            }
        }
        true
    }

    pub fn button_down(&mut self, h: HWND, p: Point, right: bool) {
        let key = self.key_under(p);
        if !right && key == Some(Key::Separator) {
            self.resize = Some(Resize {
                start_icon: self.settings.dock.icon_size,
                start: p,
                icon: self.settings.dock.icon_size,
                position: self.settings.dock.position,
            });
        }
        self.press = Some(Press { key, at: p, right });
        // SAFETY: capture for our own window (DK-31: released on button up).
        unsafe {
            SetCapture(h);
        }
        self.redraw();
    }

    /// Capture lost (Alt+Tab, Win key): cancel drags and resizes (DK-31a).
    pub fn capture_lost(&mut self) {
        let changed = self.drag.take().is_some() | self.resize.take().is_some();
        self.press = None;
        if changed {
            self.rebuild_slots();
        }
        self.redraw();
    }

    /// Button released. Returns a menu to show, if any (shown outside the state borrow).
    pub fn button_up(&mut self, p: Point, right: bool, middle: bool) -> Option<Pending> {
        let press = self.press.take();
        // SAFETY: release our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        if let Some(r) = self.resize.take() {
            let size = r.icon.round();
            let mut v = format!("{size}");
            if !v.contains('.') {
                v.push_str(".0");
            }
            self.set("dock.icon_size", &v);
            if self.settings.dock.magnified_size < size {
                self.set("dock.magnified_size", &v);
            }
            return None;
        }
        if let Some(d) = self.drag.take() {
            let result = self.drag_result(&d);
            self.finish_drag(&d, result);
            return None;
        }
        let key = self.key_under(p);
        let press = press?;
        // DK-20: press and release on the same item.
        if press.key != key || key.is_none() {
            self.redraw();
            return None;
        }
        let key = key?;
        if middle {
            self.middle_click(&key);
            return None;
        }
        if right || press.right {
            return Some(self.menu_for(&key));
        }
        self.click(&key)
    }

    pub fn blank_menu(&mut self, p: Point) -> Pending {
        let _ = p;
        Pending {
            entries: self.dock_menu(),
            at: self.menu_anchor(None),
        }
    }

    fn finish_drag(&mut self, d: &Drag, result: Option<DropResult>) {
        let id = &d.id;
        match result {
            Some(DropResult::Reorder(i)) => {
                self.pinned.move_to(id, i);
                self.save_pinned();
            }
            Some(DropResult::Remove) => {
                self.start_poof(d.cursor, id);
                self.pinned.unpin(id);
                self.save_pinned();
            }
            Some(DropResult::Pin(i)) => {
                if let Some(app) = self.pin_for_running(id) {
                    self.pinned.pin_at(app, i);
                    self.save_pinned();
                }
            }
            Some(DropResult::Nothing) | None => {}
        }
        self.refresh();
    }

    /// A pin for a running, unpinned app.
    fn pin_for_running(&self, id: &AppId) -> Option<PinnedApp> {
        let e = self.entry(id)?;
        let exe = self.exes.get(id).cloned();
        let target = match id {
            AppId::Aumid(a) => format!("shell:AppsFolder\\{a}"),
            AppId::Exe(e) => exe.clone().unwrap_or_else(|| e.clone()),
            AppId::FileManager => return None,
        };
        Some(PinnedApp {
            id: id.clone(),
            target,
            name: e.name.clone(),
            exe: exe.map(|e| e.to_lowercase()),
        })
    }

    fn click(&mut self, key: &Key) -> Option<Pending> {
        match key {
            Key::App(id) => self.activate(id),
            Key::Launcher => send_win_key(),
            Key::Downloads => return Some(self.downloads_menu()),
            Key::Folder(f) => launch::open(f.clone()),
            Key::Trash => launch::open("shell:RecycleBinFolder".into()),
            Key::Min(w) => {
                apps::bring_to_front(hwnd_from_id(*w));
            }
            Key::Separator => {}
        }
        self.redraw();
        None
    }

    /// DK-20, DK-21, APP-30.
    pub fn activate(&mut self, id: &AppId) {
        if self.settings.dock.click_to_hide && self.is_foreground(id) {
            apps::hide(id);
            return;
        }
        if apps::activate(id) == Activated::NeedsLaunch {
            self.launch(id);
        }
    }

    fn is_foreground(&self, id: &AppId) -> bool {
        // SAFETY: plain query.
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_invalid() {
            return false;
        }
        let root = mindoms_common::windows_info::root_owner(fg);
        [fg, root]
            .iter()
            .any(|&h| app_id_of(h).as_ref() == Some(id))
            || apps::windows_of(id).contains(&fg)
    }

    pub fn launch(&mut self, id: &AppId) {
        let no_occ = self.settings.general.chromium_no_occlusion;
        match self.pinned.apps.iter().find(|p| &p.id == id).cloned() {
            Some(p) => {
                let ctl = self.controller().0 as isize;
                launch::launch_pinned(p, no_occ, move |update| {
                    if let Some(u) = update {
                        crate::post_pin_update(ctl, u);
                    }
                });
            }
            None if *id == AppId::FileManager => {
                launch::new_instance(id.clone(), None, no_occ);
            }
            None => {
                let exe = self.exes.get(id).cloned();
                launch::new_instance(id.clone(), exe, no_occ);
            }
        }
        self.note_launch(id);
    }

    /// Apply what a launch learned about a pin (APP-21, APP-23).
    pub fn pin_update(&mut self, u: PinUpdate) {
        match u {
            PinUpdate::Exe(id, path) => {
                if let Some(p) = self.pinned.apps.iter_mut().find(|p| p.id == id) {
                    p.exe = Some(path.to_lowercase());
                    if p.target.to_lowercase().ends_with(".exe") {
                        p.target = path;
                    }
                    self.save_pinned();
                }
            }
            PinUpdate::Missing(id) => {
                let name = self.label(&Key::App(id));
                message(&name, &self.l10n.format("dock-app-missing", None), true);
            }
        }
    }

    /// DK-22.
    fn middle_click(&mut self, key: &Key) {
        let no_occ = self.settings.general.chromium_no_occlusion;
        match key {
            Key::App(id) => {
                let exe = self.exes.get(id).cloned().or_else(|| {
                    self.pinned
                        .apps
                        .iter()
                        .find(|p| &p.id == id)
                        .and_then(|p| p.exe.clone())
                });
                if exe.is_none() && self.entry(id).is_some_and(|e| e.windows.is_empty()) {
                    self.launch(id);
                } else {
                    launch::new_instance(id.clone(), exe, no_occ);
                    self.note_launch(id);
                }
            }
            Key::Trash => launch::open("shell:RecycleBinFolder".into()),
            Key::Downloads => {
                if let Some(d) = &self.downloads {
                    launch::open(d.to_string_lossy().into_owned());
                }
            }
            Key::Folder(f) => launch::open(f.clone()),
            _ => {}
        }
    }

    // ---- Menus ----------------------------------------------------------------------------

    fn t(&self, id: &str) -> String {
        self.l10n.format(id, None)
    }

    /// Where a menu opens for an item (DK-27), or for the blank area.
    fn menu_anchor(&self, key: Option<&Key>) -> (i32, i32, Align) {
        let Some(geo) = self.geo.as_ref() else {
            return (0, 0, Align::TopLeft);
        };
        let gap = pt_to_px(tokens::DOCK_MENU_GAP.value, geo.dpi);
        let centre = key
            .and_then(|k| self.slots.iter().position(|s| &s.key == k))
            .and_then(|i| self.icon_box(i))
            .map(|(x, y, s)| {
                (
                    geo.win.left + (x + s / 2.0) as i32,
                    geo.win.top + (y + s / 2.0) as i32,
                )
            });
        let mut cursor = POINT::default();
        // SAFETY: out pointer.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor);
        }
        let (cx, cy) = centre.unwrap_or((cursor.x, cursor.y));
        match geo.position {
            DockPosition::Bottom => (cx, geo.bg.top - gap, Align::BottomCenter),
            DockPosition::Left => (geo.bg.right + gap, cy, Align::LeftMiddle),
            DockPosition::Right => (geo.bg.left - gap, cy, Align::RightMiddle),
        }
    }

    fn menu_for(&mut self, key: &Key) -> Pending {
        let entries = match key {
            Key::App(id) => self.app_menu(id),
            Key::Trash => self.trash_menu(),
            Key::Downloads => return self.downloads_menu(),
            Key::Folder(f) => vec![
                Entry::item(self.t("dock-open"), Act::Open(f.clone())),
                Entry::item(self.t("dock-show-in-folder"), Act::ShowIn(f.clone())),
                Entry::Separator,
                Entry::item(self.t("dock-remove"), Act::RemoveFolder(f.clone())),
            ],
            Key::Min(w) => vec![Entry::item(title(hwnd_from_id(*w)), Act::Focus(*w))],
            Key::Launcher | Key::Separator => self.dock_menu(),
        };
        Pending {
            entries,
            at: self.menu_anchor(Some(key)),
        }
    }

    /// DK-23.
    fn app_menu(&self, id: &AppId) -> Vec<Entry<Act>> {
        let mut v: Vec<Entry<Act>> = Vec::new();
        let entry = self.entry(id);
        let windows: Vec<u64> = entry.map(|e| e.windows.clone()).unwrap_or_default();
        for &w in windows.iter().take(15) {
            let t = title(hwnd_from_id(w));
            if !t.is_empty() {
                v.push(Entry::item(t, Act::Focus(w)));
            }
        }
        if !v.is_empty() {
            v.push(Entry::Separator);
        }
        // Section 2: now playing (DK-23), at most 0.8 s of waiting.
        if !windows.is_empty() {
            use crate::media::Command;
            let exe = self.exes.get(id).map(String::as_str);
            if let Some(np) = crate::media::now_playing(id, exe) {
                let head = if np.artist.is_empty() {
                    np.title.clone()
                } else {
                    format!("{} — {}", np.title, np.artist)
                };
                v.push(Entry::disabled(head, Act::Nothing));
                let toggle = if np.playing {
                    "dock-media-pause"
                } else {
                    "dock-media-play"
                };
                let item = |key: &str, ok: bool, c: Command| Entry::Item {
                    text: self.t(key),
                    shortcut: None,
                    enabled: ok,
                    checked: false,
                    action: Act::Media(id.clone(), c),
                };
                v.push(item(toggle, np.can_toggle, Command::TogglePlayPause));
                v.push(item("dock-media-next", np.can_next, Command::Next));
                v.push(item(
                    "dock-media-previous",
                    np.can_previous,
                    Command::Previous,
                ));
                v.push(Entry::Separator);
            }
        }
        let fm = *id == AppId::FileManager;
        // Section 3: recent documents from the app's Jump List (DK-23).
        if !fm {
            let exe = self.exes.get(id).map(String::as_str);
            let recent = crate::recent::recent(id, exe);
            if !recent.is_empty() {
                v.push(Entry::disabled(self.t("dock-recent"), Act::Nothing));
                for r in recent {
                    v.push(Entry::item(r.name, Act::Open(r.path)));
                }
                v.push(Entry::Separator);
            }
        }
        if fm {
            v.push(Entry::item(
                self.t("dock-new-window"),
                Act::NewWindow(id.clone()),
            ));
            v.push(Entry::Separator);
        }
        let pinned = self.pinned.position(id).is_some();
        let mut opts: Vec<Entry<Act>> = Vec::new();
        if !fm {
            if pinned {
                opts.push(Entry::item(self.t("dock-remove"), Act::Remove(id.clone())));
            }
            if !pinned || !windows.is_empty() {
                opts.push(Entry::Item {
                    text: self.t("dock-keep"),
                    shortcut: None,
                    enabled: true,
                    checked: pinned,
                    action: Act::Keep(id.clone()),
                });
            }
            let name = self.label(&Key::App(id.clone()));
            let on = launch::opens_at_login(&name);
            opts.push(Entry::Item {
                text: self.t("dock-open-at-login"),
                shortcut: None,
                enabled: true,
                checked: on,
                action: Act::Login(id.clone(), !on),
            });
        }
        if let Some(path) = self.show_path(id) {
            opts.push(Entry::item(
                self.t("dock-show-in-folder"),
                Act::ShowIn(path),
            ));
        }
        if !opts.is_empty() {
            v.push(Entry::Submenu {
                text: self.t("dock-options"),
                enabled: true,
                children: opts,
            });
            v.push(Entry::Separator);
        }
        if windows.is_empty() && !fm {
            v.push(Entry::item(self.t("dock-open"), Act::Launch(id.clone())));
        } else {
            v.push(Entry::item(self.t("dock-hide"), Act::Hide(id.clone())));
            if !fm {
                v.push(Entry::item(self.t("dock-quit"), Act::Quit(id.clone())));
            }
        }
        v
    }

    fn show_path(&self, id: &AppId) -> Option<String> {
        if let Some(p) = self.pinned.apps.iter().find(|p| &p.id == id) {
            if !p.target.starts_with("shell:") && !p.target.is_empty() {
                return Some(p.target.clone());
            }
            if let Some(e) = &p.exe {
                return Some(e.clone());
            }
        }
        self.exes.get(id).cloned()
    }

    /// DK-25.
    fn trash_menu(&self) -> Vec<Entry<Act>> {
        vec![
            Entry::item(self.t("dock-open"), Act::OpenTrash),
            Entry::Separator,
            Entry::Item {
                text: self.t("dock-trash-empty"),
                shortcut: None,
                enabled: !self.trash_is_empty(),
                checked: false,
                action: Act::EmptyTrash,
            },
        ]
    }

    /// DK-20: the 12 newest files in Downloads, then "Open in File Explorer".
    fn downloads_menu(&self) -> Pending {
        let mut v: Vec<Entry<Act>> = Vec::new();
        if let Some(dir) = &self.downloads {
            let files = recent_files(dir, 12);
            if files.is_empty() {
                v.push(Entry::disabled(self.t("dock-downloads-none"), Act::Nothing));
            }
            for (name, path) in files {
                v.push(Entry::item(name, Act::Open(path)));
            }
            v.push(Entry::Separator);
            v.push(Entry::item(
                self.t("dock-downloads-open"),
                Act::Open(dir.to_string_lossy().into_owned()),
            ));
        }
        Pending {
            entries: v,
            at: self.menu_anchor(Some(&Key::Downloads)),
        }
    }

    /// DK-26, plus the position choice (the DK-60 position is P0 and M1 has no settings
    /// window yet).
    fn dock_menu(&self) -> Vec<Entry<Act>> {
        let d = &self.settings.dock;
        let check = |text: String, checked: bool, action: Act| Entry::Item {
            text,
            shortcut: None,
            enabled: true,
            checked,
            action,
        };
        let auto = d.autohide == AutoHide::Always;
        let smart = d.autohide == AutoHide::Smart;
        vec![
            check(
                self.t("dock-autohide"),
                auto,
                Act::Autohide(if auto {
                    AutoHide::Off
                } else {
                    AutoHide::Always
                }),
            ),
            check(
                self.t("dock-smart-hide"),
                smart,
                Act::Autohide(if smart {
                    AutoHide::Off
                } else {
                    AutoHide::Smart
                }),
            ),
            check(
                self.t("dock-magnify"),
                d.magnification,
                Act::Magnify(!d.magnification),
            ),
            Entry::Separator,
            Entry::Submenu {
                text: self.t("dock-position"),
                enabled: true,
                children: [
                    (DockPosition::Left, "dock-position-left"),
                    (DockPosition::Bottom, "dock-position-bottom"),
                    (DockPosition::Right, "dock-position-right"),
                ]
                .into_iter()
                .map(|(p, k)| check(self.t(k), d.position == p, Act::Position(p)))
                .collect(),
            },
            Entry::Submenu {
                text: self.t("dock-appearance"),
                enabled: true,
                children: [
                    (DockColor::Auto, "dock-appearance-auto"),
                    (DockColor::Light, "dock-appearance-light"),
                    (DockColor::Dark, "dock-appearance-dark"),
                ]
                .into_iter()
                .map(|(c, k)| check(self.t(k), d.background_color == c, Act::Color(c)))
                .collect(),
            },
            Entry::Separator,
            Entry::item(self.t("dock-settings"), Act::Settings),
        ]
    }

    pub fn run(&mut self, act: Act) {
        match act {
            Act::Focus(w) => {
                apps::bring_to_front(hwnd_from_id(w));
            }
            Act::Media(id, c) => {
                let exe = self.exes.get(&id).cloned();
                crate::media::send(id, exe, c);
            }
            Act::Open(p) => launch::open(p),
            Act::ShowIn(p) => launch::show_in_folder(p),
            Act::Remove(id) => {
                self.pinned.unpin(&id);
                self.save_pinned();
                self.refresh();
            }
            Act::Keep(id) => {
                if self.pinned.unpin(&id).is_none() {
                    if let Some(app) = self.pin_for_running(&id) {
                        let n = self.pinned.apps.len();
                        self.pinned.pin_at(app, n);
                    }
                }
                self.save_pinned();
                self.refresh();
            }
            Act::Login(id, on) => {
                let app = self
                    .pinned
                    .apps
                    .iter()
                    .find(|p| p.id == id)
                    .cloned()
                    .or_else(|| self.pin_for_running(&id));
                if let Some(app) = app {
                    launch::set_open_at_login(&app, on);
                }
            }
            Act::Hide(id) => apps::hide(&id),
            Act::Quit(id) => apps::quit(&id),
            Act::Launch(id) => self.launch(&id),
            Act::NewWindow(id) => {
                launch::new_instance(id, None, false);
            }
            Act::OpenTrash => launch::open("shell:RecycleBinFolder".into()),
            Act::EmptyTrash => {
                if confirm(
                    &self.t("dock-trash-confirm-title"),
                    &self.t("dock-trash-confirm-body"),
                ) {
                    let ctl = self.controller().0 as isize;
                    std::thread::spawn(move || {
                        if let Err(e) = protect::empty_recycle_bin() {
                            tracing::warn!("cannot empty the Recycle Bin: {e}");
                        }
                        crate::post_refresh(ctl);
                    });
                }
            }
            Act::Autohide(m) => {
                let v = match m {
                    AutoHide::Off => "\"off\"",
                    AutoHide::Always => "\"always\"",
                    AutoHide::Smart => "\"smart\"",
                    AutoHide::Never => "\"never\"",
                };
                self.set("dock.autohide", v);
            }
            Act::Magnify(on) => self.set("dock.magnification", if on { "true" } else { "false" }),
            Act::Position(p) => {
                let v = match p {
                    DockPosition::Bottom => "\"bottom\"",
                    DockPosition::Left => "\"left\"",
                    DockPosition::Right => "\"right\"",
                };
                self.set("dock.position", v);
            }
            Act::Color(c) => {
                let v = match c {
                    DockColor::Auto => "\"auto\"",
                    DockColor::Light => "\"light\"",
                    DockColor::Dark => "\"dark\"",
                    DockColor::Accent => "\"accent\"",
                };
                self.set("dock.background_color", v);
            }
            Act::Settings => {
                let f = paths::settings_file().to_string_lossy().into_owned();
                std::thread::spawn(move || {
                    let _ = std::process::Command::new("notepad.exe").arg(f).spawn();
                });
            }
            Act::RemoveFolder(f) => {
                self.pinned.folders.retain(|x| x.path != f);
                self.save_pinned();
                self.refresh();
            }
            Act::Nothing => {}
        }
    }

    // ---- File drops (DK-40 to DK-43) ------------------------------------------------------

    /// Drop effect for dragging `files` over screen point `p`.
    pub fn drop_effect(&mut self, p: Point, files: &[String]) -> DropKind {
        let key = self.key_under(p);
        let kind = classify_drop(key.as_ref(), files);
        let hover = match kind {
            DropKind::Trash | DropKind::OpenWith(_) => key,
            _ => None,
        };
        if hover != self.drop_hover {
            self.drop_hover = hover;
            self.redraw();
        }
        kind
    }

    pub fn drop_leave(&mut self) {
        if self.drop_hover.take().is_some() {
            self.redraw();
        }
    }

    pub fn drop_files(&mut self, p: Point, files: Vec<String>) {
        self.drop_hover = None;
        let key = self.key_under(p);
        match classify_drop(key.as_ref(), &files) {
            DropKind::Trash => {
                let title = self.t("dock-protected-title");
                let body = self.t("dock-protected-body");
                std::thread::spawn(move || {
                    // SAFETY: COM for the shell file operation on this thread.
                    let _ = unsafe {
                        windows::Win32::System::Com::CoInitializeEx(
                            None,
                            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
                        )
                    };
                    let r = protect::recycle(&files, None);
                    if let Some(e) = &r.error {
                        tracing::warn!("{e}");
                    }
                    let skipped: Vec<String> = r.skipped.into_iter().map(|(p, _)| p).collect();
                    report_skipped(title, body, skipped);
                });
            }
            DropKind::OpenWith(id) => {
                let how = match &id {
                    AppId::Aumid(a) => Some(PinnedOrRunning::Aumid(a.clone())),
                    AppId::FileManager => Some(PinnedOrRunning::Exe("explorer.exe".into())),
                    AppId::Exe(_) => self
                        .show_path(&id)
                        .filter(|p| p.to_lowercase().ends_with(".exe"))
                        .or_else(|| self.exes.get(&id).cloned())
                        .map(PinnedOrRunning::Exe),
                };
                if let Some(h) = how {
                    launch::open_with(h, files);
                }
            }
            DropKind::Pin => {
                // DK-42: pin before the slot under the pointer.
                let index = self.pin_index_at(p);
                let mut at = index;
                for f in &files {
                    if let Some(app) = launch::pin_for_file(f) {
                        if app.id == AppId::FileManager {
                            continue;
                        }
                        self.pinned.pin_at(app, at);
                        at += 1;
                    }
                }
                self.save_pinned();
                self.refresh();
            }
            DropKind::PinFolder => {
                for f in &files {
                    if !self
                        .pinned
                        .folders
                        .iter()
                        .any(|x| x.path.eq_ignore_ascii_case(f))
                    {
                        let name = std::path::Path::new(f)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| f.clone());
                        self.pinned.folders.push(PinnedFolder {
                            path: f.clone(),
                            name,
                        });
                    }
                }
                self.save_pinned();
                self.refresh();
            }
            DropKind::None => {}
        }
        self.redraw();
    }

    fn pin_index_at(&self, p: Point) -> usize {
        let Some(geo) = self.geo.as_ref() else {
            return self.pinned.apps.len();
        };
        let Some(region) = self.pinned_region(&AppId::FileManager) else {
            return self.pinned.apps.len();
        };
        let (along, _) = geo.local(p);
        drag::insertion_index(&region.centers, along as i32)
    }
}

/// What dropping files on the Dock does.
#[derive(Debug, Clone, PartialEq)]
pub enum DropKind {
    None,
    Trash,
    OpenWith(AppId),
    Pin,
    PinFolder,
}

fn is_pinnable(f: &str) -> bool {
    let l = f.to_lowercase();
    l.ends_with(".lnk") || l.ends_with(".exe") || l.ends_with(".url")
}

/// DK-41 to DK-43.
pub fn classify_drop(key: Option<&Key>, files: &[String]) -> DropKind {
    if files.is_empty() {
        return DropKind::None;
    }
    let all_dirs = files.iter().all(|f| std::path::Path::new(f).is_dir());
    let all_pinnable = files.iter().all(|f| is_pinnable(f));
    match key {
        Some(Key::Trash) => DropKind::Trash,
        Some(Key::App(id)) if !all_pinnable => DropKind::OpenWith(id.clone()),
        Some(Key::App(_)) | Some(Key::Separator) | Some(Key::Launcher) | None if all_pinnable => {
            DropKind::Pin
        }
        Some(Key::Separator) | Some(Key::Downloads) | Some(Key::Min(_)) | None if all_dirs => {
            DropKind::PinFolder
        }
        _ => DropKind::None,
    }
}

/// Newest visible files of a folder, by creation time (DK-20).
fn recent_files(dir: &std::path::Path, n: usize) -> Vec<(String, String)> {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    let Ok(it) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<(std::time::SystemTime, String, String)> = it
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            if m.file_attributes() & (HIDDEN | SYSTEM) != 0 {
                return None;
            }
            let t = m.created().or_else(|_| m.modified()).ok()?;
            Some((
                t,
                e.file_name().to_string_lossy().into_owned(),
                e.path().to_string_lossy().into_owned(),
            ))
        })
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.0));
    v.into_iter().take(n).map(|(_, a, b)| (a, b)).collect()
}

/// A menu waiting to be shown once the state is no longer borrowed.
pub struct Pending {
    pub entries: Vec<Entry<Act>>,
    pub at: (i32, i32, Align),
}

/// Show a menu and run the choice (COM-20 through `popup::track`).
pub fn show(p: Pending) {
    if p.entries.is_empty() {
        return;
    }
    with(|a| {
        a.menu_open = true;
        a.hover = None;
        a.redraw();
    });
    let (x, y, align) = p.at;
    let out = popup::track(&p.entries, x, y, align, |_| None, true);
    with(|a| {
        a.menu_open = false;
        a.redraw();
    });
    if let Some(act) = out.chosen {
        with(|a| a.run(act));
    }
}

/// Mouse messages of the background window.
pub fn on_mouse(h: HWND, msg: u32, wparam: usize, lparam: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN,
        WM_RBUTTONUP,
    };
    let p = screen_point(h, lparam);
    let pending = match msg {
        WM_MOUSEMOVE => {
            with(|a| a.mouse_move(h, p, wparam & 0x1 != 0));
            None
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            with(|a| a.button_down(h, p, msg == WM_RBUTTONDOWN));
            None
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => with(|a| {
            let r = a.button_up(p, msg == WM_RBUTTONUP, msg == WM_MBUTTONUP);
            if r.is_none() && msg == WM_RBUTTONUP && a.key_under(p).is_none() {
                return Some(a.blank_menu(p));
            }
            r
        })
        .flatten(),
        _ => None,
    };
    if let Some(p) = pending {
        show(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_rules() {
        let lnk = vec!["C:\\x\\a.lnk".to_string()];
        let txt = vec!["C:\\x\\a.txt".to_string()];
        assert_eq!(classify_drop(Some(&Key::Trash), &lnk), DropKind::Trash);
        assert_eq!(classify_drop(None, &lnk), DropKind::Pin);
        assert_eq!(
            classify_drop(Some(&Key::App(AppId::FileManager)), &txt),
            DropKind::OpenWith(AppId::FileManager)
        );
        assert_eq!(classify_drop(Some(&Key::Downloads), &lnk), DropKind::None);
        assert_eq!(classify_drop(None, &txt), DropKind::None);
    }
}

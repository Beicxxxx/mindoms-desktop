//! Mindoms Dock process (spec 05).

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod dock;
mod drop;
mod icons;
mod input;
mod launch;
mod media;
mod recent;

use std::cell::Cell;
use std::sync::{Mutex, OnceLock};

use mindoms_common::heartbeat::Heartbeat;
use mindoms_common::ipc::{self, component_class, SHELL_CLASS};
use mindoms_common::msgloop::{self, Hidden};
use mindoms_common::win::WideString;
use mindoms_common::{paths, Component};
use mindoms_core::geometry::Point;
use mindoms_core::ipc::Message;
use mindoms_i18n::{Localizer, SupportedLocale};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, KillTimer, PostMessageW, RegisterShellHookWindow, RegisterWindowMessageW,
    SetTimer, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
    HTTRANSPARENT, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP,
    WM_CAPTURECHANGED, WM_COPYDATA, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCHITTEST, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_TIMER,
};

use crate::dock::{
    BG_CLASS, ICON_CLASS, POOF_CLASS, THUMB_CLASS, TIMER_DISPLAYS, TIMER_FRAME, TIMER_POLL,
    TIMER_REFRESH, TIMER_TICK, ZONE_CLASS,
};

pub(crate) const STEM: &str = Component::Dock.executable_stem();
const CONTROLLER_CLASS: &str = "Mindoms.Dock.Controller";
/// Icon pixels are ready.
const WM_APP_ICONS: u32 = WM_APP + 1;
/// A launch reported a pin update (payload in `PIN_UPDATES`).
const WM_APP_PIN: u32 = WM_APP + 2;
/// Refresh the model (e.g. after emptying the Trash).
const WM_APP_REFRESH: u32 = WM_APP + 3;
/// Run a queued file drop.
const WM_APP_DROP: u32 = WM_APP + 4;

/// `HSHELL_FLASH` (`HSHELL_REDRAW | HSHELL_HIGHBIT`), not in the metadata.
const HSHELL_FLASH: u32 = 0x8006;
const WM_MOUSELEAVE: u32 = 0x02A3;

static HEARTBEAT: OnceLock<Heartbeat> = OnceLock::new();
static PIN_UPDATES: Mutex<Vec<launch::PinUpdate>> = Mutex::new(Vec::new());

fn beat() {
    if let Some(h) = HEARTBEAT.get() {
        h.beat();
    }
}

thread_local! {
    static CONTROLLER: Cell<Option<HWND>> = const { Cell::new(None) };
    static SHELLHOOK: Cell<u32> = const { Cell::new(0) };
}

fn post(ctl: isize, msg: u32) {
    // SAFETY: posting to a window of this process.
    unsafe {
        let _ = PostMessageW(Some(HWND(ctl as *mut _)), msg, WPARAM(0), LPARAM(0));
    }
}

pub(crate) fn post_pin_update(ctl: isize, u: launch::PinUpdate) {
    if let Ok(mut v) = PIN_UPDATES.lock() {
        v.push(u);
    }
    post(ctl, WM_APP_PIN);
}

pub(crate) fn post_refresh(ctl: isize) {
    post(ctl, WM_APP_REFRESH);
}

pub(crate) fn post_drop() {
    if let Some(h) = CONTROLLER.with(Cell::get) {
        post(h.0 as isize, WM_APP_DROP);
    }
}

fn locale() -> SupportedLocale {
    use mindoms_core::settings::Language;
    let s = mindoms_common::settings::load(&paths::settings_file());
    match s.general.language {
        Language::ZhCn => SupportedLocale::ZhCn,
        Language::EnUs => SupportedLocale::EnUs,
        Language::Auto => {
            let mut buf = [0u16; 85];
            // SAFETY: valid buffer.
            let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
            if n > 1 {
                SupportedLocale::negotiate(&String::from_utf16_lossy(&buf[..n as usize - 1]))
            } else {
                SupportedLocale::FALLBACK
            }
        }
    }
}

fn schedule_refresh() {
    if let Some(h) = CONTROLLER.with(Cell::get) {
        // SAFETY: timer on our own window.
        unsafe {
            SetTimer(Some(h), TIMER_REFRESH, 120, None);
        }
    }
}

unsafe extern "system" fn message_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_COPYDATA {
        // SAFETY: we are handling WM_COPYDATA right now.
        let Some(msg) = (unsafe { ipc::decode_copydata(l) }) else {
            return LRESULT(0);
        };
        match msg {
            Message::SettingsChanged { .. } => {
                dock::with(|a| a.reload_settings());
            }
            Message::FullScreen { monitor, on } => {
                dock::with(|a| a.set_full_screen(&monitor, on));
            }
            Message::Quit | Message::QuitForRestart => msgloop::quit(0),
            _ => {}
        }
        return LRESULT(1);
    }
    // SAFETY: default handling.
    unsafe { msgloop::default_proc(h, m, w, l) }
}

unsafe extern "system" fn controller_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let shellhook = SHELLHOOK.with(Cell::get);
    if shellhook != 0 && m == shellhook {
        let code = (w.0 & 0x7FFF) as u32;
        if w.0 as u32 == HSHELL_FLASH {
            let target = HWND(l.0 as *mut _);
            dock::with(|a| a.flash(target));
        } else if matches!(code, 1 | 2 | 4 | 6) {
            // Created, destroyed, activated, redraw.
            schedule_refresh();
        }
        return LRESULT(0);
    }
    match m {
        WM_TIMER => {
            match w.0 {
                TIMER_FRAME => {
                    dock::with(|a| a.frame());
                }
                TIMER_POLL => {
                    dock::with(|a| a.poll());
                }
                TIMER_TICK => {
                    dock::with(|a| {
                        a.tick();
                        a.raise();
                    });
                }
                TIMER_REFRESH | TIMER_DISPLAYS => {
                    // SAFETY: our own timer.
                    unsafe {
                        let _ = KillTimer(Some(h), w.0);
                    }
                    if w.0 == TIMER_DISPLAYS {
                        dock::with(|a| a.displays_changed());
                    } else {
                        dock::with(|a| a.refresh());
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_ICONS => {
            dock::with(|a| a.icons_ready());
            LRESULT(0)
        }
        WM_APP_PIN => {
            let v: Vec<_> = PIN_UPDATES
                .lock()
                .map(|mut v| std::mem::take(&mut *v))
                .unwrap_or_default();
            for u in v {
                dock::with(|a| a.pin_update(u));
            }
            LRESULT(0)
        }
        WM_APP_REFRESH => {
            dock::with(|a| a.tick());
            LRESULT(0)
        }
        WM_APP_DROP => {
            drop::run_deferred();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            // COM-30: wait for things to settle.
            // SAFETY: timer on our own window.
            unsafe {
                SetTimer(Some(h), TIMER_DISPLAYS, 1200, None);
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            dock::with(|a| a.theme_changed());
            // The work area or menu bar may have changed size (DK-65).
            // SAFETY: timer on our own window.
            unsafe {
                SetTimer(Some(h), TIMER_DISPLAYS, 300, None);
            }
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { msgloop::default_proc(h, m, w, l) },
    }
}

/// The background window takes all Dock input (DK-02).
unsafe extern "system" fn bg_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => mindoms_ui::window::mouse_activate(),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_MBUTTONDOWN | WM_MBUTTONUP => {
            input::on_mouse(h, m, w.0, l.0);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            dock::with(|a| a.mouse_leave());
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            dock::with(|a| {
                if a.press.is_some() || a.drag.is_some() || a.resize.is_some() {
                    a.capture_lost();
                }
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let mut p = windows::Win32::Foundation::POINT::default();
            // SAFETY: out pointer.
            let _ = unsafe { GetCursorPos(&mut p) };
            if dock::with(|a| a.set_cursor(Point::new(p.x, p.y))).unwrap_or(false) {
                return LRESULT(1);
            }
            // SAFETY: default handling.
            unsafe { msgloop::default_proc(h, m, w, l) }
        }
        WM_DPICHANGED => {
            dock::with(|a| a.displays_changed());
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { msgloop::default_proc(h, m, w, l) },
    }
}

/// Thumbnail and icon windows never take input (they are also click-through).
unsafe extern "system" fn passive_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => mindoms_ui::window::mouse_activate(),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        // SAFETY: default handling.
        _ => unsafe { msgloop::default_proc(h, m, w, l) },
    }
}

unsafe extern "system" fn win_event(
    _: HWINEVENTHOOK,
    event: u32,
    _: HWND,
    obj: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if obj != OBJID_WINDOW.0 {
        return;
    }
    if event == EVENT_SYSTEM_FOREGROUND {
        // Smart hide reacts to the new foreground on its next poll.
        dock::with(|a| a.animate_start());
    } else {
        schedule_refresh();
    }
}

fn main() {
    // SAFETY: before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    mindoms_common::logging::init(STEM);
    mindoms_common::crash::install(STEM, None);
    // SAFETY: first COM/OLE call on the UI thread (drag and drop needs OLE).
    if let Err(e) = unsafe { OleInitialize(None) } {
        tracing::error!("cannot initialize OLE: {e}");
    }

    let l10n = match Localizer::new(locale()) {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("cannot load messages: {e}");
            return;
        }
    };
    match Heartbeat::create(STEM) {
        Ok(h) => {
            let _ = HEARTBEAT.set(h);
        }
        Err(e) => tracing::error!("cannot create heartbeat: {e}"),
    }

    let class = component_class(STEM);
    msgloop::register_class(&class, Some(message_proc));
    if let Err(e) = msgloop::create_hidden(&class, Hidden::MessageOnly) {
        tracing::error!("cannot create message window: {e}");
        return;
    }
    msgloop::register_class(CONTROLLER_CLASS, Some(controller_proc));
    let controller = match msgloop::create_hidden(CONTROLLER_CLASS, Hidden::TopLevel) {
        Ok(h) => h,
        Err(e) => {
            tracing::error!("cannot create controller window: {e}");
            return;
        }
    };
    CONTROLLER.with(|c| c.set(Some(controller)));
    msgloop::register_class(BG_CLASS, Some(bg_proc));
    msgloop::register_class(ZONE_CLASS, Some(bg_proc));
    msgloop::register_class(THUMB_CLASS, Some(passive_proc));
    msgloop::register_class(ICON_CLASS, Some(passive_proc));
    msgloop::register_class(POOF_CLASS, Some(passive_proc));
    ipc::send(
        SHELL_CLASS,
        &Message::Hello {
            component: STEM.into(),
            pid: std::process::id(),
        },
        1000,
    );

    // Shell hook: window created/destroyed and attention requests (DK-14).
    let name = WideString::new("SHELLHOOK");
    // SAFETY: plain registrations for our own window.
    unsafe {
        SHELLHOOK.with(|s| s.set(RegisterWindowMessageW(name.as_pcwstr())));
        if !RegisterShellHookWindow(controller).as_bool() {
            tracing::warn!("cannot register the shell hook window");
        }
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        SetWinEventHook(
            EVENT_SYSTEM_MINIMIZESTART,
            EVENT_SYSTEM_MINIMIZEEND,
            None,
            Some(win_event),
            0,
            0,
            flags,
        );
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(win_event),
            0,
            0,
            flags,
        );
    }

    if let Err(e) = mindoms_ui::popup::init(beat) {
        tracing::error!("cannot create menu host: {e}");
    }
    if let Err(e) = dock::start(l10n, controller, WM_APP_ICONS) {
        tracing::error!("cannot start the Dock: {e}");
        return;
    }
    ipc::send(
        SHELL_CLASS,
        &Message::Ready {
            component: STEM.into(),
        },
        1000,
    );
    msgloop::run(HEARTBEAT.get(), || {});
    tracing::info!("Dock exiting");
}

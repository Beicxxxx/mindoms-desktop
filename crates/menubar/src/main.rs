//! Mindoms menu bar process (spec 04) and system tray host (spec 03).

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod actions;
mod appmenu;
mod bar;
mod probe;
mod status;
mod tray_host;
mod wallpaper;

use std::cell::RefCell;
use std::sync::OnceLock;

use mindoms_common::heartbeat::Heartbeat;
use mindoms_common::ipc::{self, component_class, SHELL_CLASS};
use mindoms_common::msgloop::{self, Hidden};
use mindoms_common::{paths, Component};
use mindoms_core::ipc::Message;
use mindoms_i18n::{Localizer, SupportedLocale};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SetTimer, WM_APP, WM_COPYDATA, WM_DISPLAYCHANGE, WM_SETTINGCHANGE, WM_TIMER,
};

pub(crate) const STEM: &str = Component::MenuBar.executable_stem();
const CONTROLLER_CLASS: &str = "Mindoms.MenuBar.Controller";
/// Tray icons changed.
pub(crate) const WM_APP_TRAY: u32 = WM_APP + 1;
/// Wi-Fi, sound or Bluetooth changed.
const WM_APP_STATUS: u32 = WM_APP + 2;
const WM_APP_WALLPAPER: u32 = WM_APP + 3;
/// Rebuild bars after a display change (debounced, COM-30).
const TIMER_DISPLAYS: usize = 1;

static HEARTBEAT: OnceLock<Heartbeat> = OnceLock::new();

fn beat() {
    if let Some(h) = HEARTBEAT.get() {
        h.beat();
    }
}

thread_local! {
    static CONTROLLER: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

pub(crate) fn controller() -> Option<HWND> {
    CONTROLLER.with(|c| *c.borrow())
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

fn exit(restarting: bool) {
    tray_host::stop(restarting);
    msgloop::quit(0);
}

unsafe extern "system" fn message_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_COPYDATA {
        // SAFETY: we are handling WM_COPYDATA right now.
        let Some(msg) = (unsafe { ipc::decode_copydata(l) }) else {
            return LRESULT(0);
        };
        match msg {
            Message::SettingsChanged { .. } => bar::with(|a| a.reload_settings()),
            Message::FullScreen { monitor, on } => bar::with(|a| a.set_full_screen(&monitor, on)),
            Message::Quit => {
                exit(false);
                None
            }
            Message::QuitForRestart => {
                exit(true);
                None
            }
            _ => None,
        };
        return LRESULT(1);
    }
    // SAFETY: default handling.
    unsafe { msgloop::default_proc(h, m, w, l) }
}

unsafe extern "system" fn controller_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_APP_TRAY => {
            bar::with(|a| a.tray_changed());
            LRESULT(0)
        }
        WM_APP_STATUS => {
            bar::with(|a| a.tick());
            LRESULT(0)
        }
        WM_APP_WALLPAPER => {
            bar::with(|a| a.wallpaper_changed());
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            // COM-30: never rebuild windows inside the notification; wait for things to settle.
            // SAFETY: timer on our own window.
            unsafe {
                SetTimer(Some(h), TIMER_DISPLAYS, 1200, None);
            }
            LRESULT(0)
        }
        WM_TIMER if w.0 == TIMER_DISPLAYS => {
            // SAFETY: our own timer.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(h), TIMER_DISPLAYS);
            }
            bar::with(|a| a.sync_monitors());
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            // "ImmersiveColorSet": light/dark changed (MB-03); also catches other changes.
            bar::with(|a| a.theme_changed());
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { msgloop::default_proc(h, m, w, l) },
    }
}

fn main() {
    // SAFETY: before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    mindoms_common::logging::init(STEM);
    mindoms_common::crash::install(STEM, None);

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
    match msgloop::create_hidden(CONTROLLER_CLASS, Hidden::TopLevel) {
        Ok(h) => CONTROLLER.with(|c| *c.borrow_mut() = Some(h)),
        Err(e) => tracing::error!("cannot create controller window: {e}"),
    }
    ipc::send(
        SHELL_CLASS,
        &Message::Hello {
            component: STEM.into(),
            pid: std::process::id(),
        },
        1000,
    );

    if let Err(e) = mindoms_ui::popup::init(beat) {
        tracing::error!("cannot create menu host: {e}");
    }
    if let Err(e) = bar::start(l10n) {
        tracing::error!("cannot start the menu bar: {e}");
        return;
    }
    if let Err(e) = tray_host::start(|| {
        if let Some(h) = controller() {
            // SAFETY: posting to our own window; never re-enters the tray host.
            unsafe {
                let _ = PostMessageW(Some(h), WM_APP_TRAY, WPARAM(0), LPARAM(0));
            }
        }
    }) {
        tracing::error!("cannot create the tray host: {e}");
    }

    let ctl = controller().map(|h| h.0 as isize);
    // Wallpaper brightness for a transparent bar (MB-03), off the UI thread.
    wallpaper::start(move || {
        if let Some(h) = ctl {
            // SAFETY: posting to our own window.
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(h as *mut _)),
                    WM_APP_WALLPAPER,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    });
    bar::with(|a| a.theme_changed());
    // Wi-Fi, sound and Bluetooth (MB-27, MB-29) on a background thread (MB-42).
    probe::start(move || {
        if let Some(h) = ctl {
            // SAFETY: posting to our own window.
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP_STATUS, WPARAM(0), LPARAM(0));
            }
        }
    });

    ipc::send(
        SHELL_CLASS,
        &Message::Ready {
            component: STEM.into(),
        },
        1000,
    );
    msgloop::run(HEARTBEAT.get(), || {
        bar::with(|a| a.tick());
    });
    tracing::info!("menu bar exiting");
}

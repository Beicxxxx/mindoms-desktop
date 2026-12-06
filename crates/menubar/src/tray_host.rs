//! The system tray host (spec 03).
//!
//! A hidden `Shell_TrayWnd` with a `TrayNotifyWnd` child receives the notify-icon data that
//! apps send to "the taskbar". Every message is also forwarded to Explorer's (hidden) taskbar,
//! so Explorer stays in sync and can take over at exit.

use std::cell::RefCell;

use mindoms_common::msgloop;
use mindoms_common::win::{now_ms, WideString};
use mindoms_common::windows_info::{is_mindoms_process, pid_of};
use mindoms_core::tray::{
    click_messages, decode, Click, DoubleClickTracker, IconKey, TrayIcon, TrayStore,
    COPYDATA_NOTIFYICON,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CopyIcon, CreateWindowExW, DestroyIcon, DestroyWindow, FindWindowExW,
    FindWindowW, GetPropW, IsWindow, KillTimer, PostMessageW, RegisterWindowMessageW, RemovePropW,
    SendMessageTimeoutW, SendNotifyMessageW, SetPropW, SetTimer, SetWindowPos, HICON,
    HWND_BROADCAST, HWND_TOPMOST, SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, WINDOWPOS, WM_ACTIVATEAPP, WM_COMMAND, WM_COPYDATA, WM_TIMER, WM_USER,
    WM_WINDOWPOSCHANGING, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const HOST_CLASS: &str = "Shell_TrayWnd";
const NOTIFY_CLASS: &str = "TrayNotifyWnd";
const TASKBAND_PROP: &str = "TaskbandHWND";
const TIMER_CHECK: usize = 1;
/// First registered-message id; registered messages (e.g. TaskbarCreated) are never forwarded.
const REGISTERED_MESSAGE_BASE: u32 = 0xC000;

struct Host {
    hwnd: HWND,
    store: TrayStore,
    taskbar_created: u32,
    /// Waiting for a previous Mindoms tray host to go away before recalling icons (TRY-20).
    recall_after: Option<u64>,
    last_cleanup_ms: u64,
    dbl: DoubleClickTracker,
    on_change: Box<dyn Fn()>,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    HOST.with(|h| h.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Explorer's own taskbar window, if any (the first `Shell_TrayWnd` not in a Mindoms process).
fn explorer_tray() -> Option<HWND> {
    let class = WideString::new(HOST_CLASS);
    let mut after: Option<HWND> = None;
    loop {
        // SAFETY: valid class string.
        let h = unsafe { FindWindowExW(None, after, class.as_pcwstr(), None).ok()? };
        if !is_mindoms_process(pid_of(h)) {
            return Some(h);
        }
        after = Some(h);
    }
}

/// Another Mindoms process's tray host (a shell restart in progress).
fn other_mindoms_host(me: HWND) -> bool {
    let class = WideString::new(HOST_CLASS);
    let mut after: Option<HWND> = None;
    loop {
        // SAFETY: valid class string.
        let Ok(h) = (unsafe { FindWindowExW(None, after, class.as_pcwstr(), None) }) else {
            return false;
        };
        if h != me && pid_of(h) != std::process::id() && is_mindoms_process(pid_of(h)) {
            return true;
        }
        after = Some(h);
    }
}

fn forward(m: u32, w: WPARAM, l: LPARAM) -> Option<usize> {
    let target = explorer_tray()?;
    let mut result = 0usize;
    // SAFETY: bounded by timeout and "abort if hung"; WM_COPYDATA data is re-marshalled.
    let ok =
        unsafe { SendMessageTimeoutW(target, m, w, l, SMTO_ABORTIFHUNG, 300, Some(&mut result)) };
    (ok.0 != 0).then_some(result)
}

impl Host {
    /// TRY-01: stay ahead of Explorer's taskbar in the class search order.
    fn keep_first(&self) {
        let class = WideString::new(HOST_CLASS);
        // SAFETY: valid class string.
        let first = unsafe { FindWindowW(class.as_pcwstr(), None) }.ok();
        if first != Some(self.hwnd) {
            // SAFETY: plain positioning, never activates.
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    /// TRY-02: mirror Explorer's `TaskbandHWND` property.
    fn sync_taskband(&self) {
        let name = WideString::new(TASKBAND_PROP);
        // SAFETY: property reads/writes; values are opaque handles.
        unsafe {
            let theirs = explorer_tray()
                .map(|e| GetPropW(e, name.as_pcwstr()))
                .filter(|v| !v.0.is_null());
            let mine = GetPropW(self.hwnd, name.as_pcwstr());
            match theirs {
                Some(v) if v != mine => {
                    let _ = SetPropW(self.hwnd, name.as_pcwstr(), Some(v));
                }
                None if !mine.0.is_null() => {
                    let _ = RemovePropW(self.hwnd, name.as_pcwstr());
                }
                _ => {}
            }
        }
    }

    fn recall_icons(&self) {
        // SAFETY: broadcast without waiting.
        unsafe {
            let _ = SendNotifyMessageW(HWND_BROADCAST, self.taskbar_created, WPARAM(0), LPARAM(0));
        }
    }

    fn tick(&mut self) {
        self.keep_first();
        self.sync_taskband();
        let now = now_ms();
        if let Some(deadline) = self.recall_after {
            if !other_mindoms_host(self.hwnd) || now >= deadline {
                self.recall_after = None;
                self.recall_icons();
                self.keep_first();
            }
        }
        if now.saturating_sub(self.last_cleanup_ms) >= 5000 {
            self.last_cleanup_ms = now;
            self.cleanup();
        }
    }

    /// TRY-12: drop icons whose window is gone.
    fn cleanup(&mut self) {
        // SAFETY: IsWindow on sign-extended 32-bit handles.
        let dead = self
            .store
            .remove_dead(|h| unsafe { IsWindow(Some(hwnd32(h))).as_bool() });
        if !dead.is_empty() {
            destroy_copies(&dead);
            (self.on_change)();
        }
    }

    fn on_copydata(&mut self, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: lParam of a WM_COPYDATA being handled.
        let cds = unsafe { (l.0 as *const COPYDATASTRUCT).as_ref() };
        let mut handled = false;
        if let Some(cds) = cds.filter(|c| c.dwData == COPYDATA_NOTIFYICON && !c.lpData.is_null()) {
            // SAFETY: the sender provided cbData readable bytes.
            let bytes =
                unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
            if let Some(msg) = decode(bytes) {
                let out = self.store.apply(&msg);
                handled = out.handled;
                if let Some((key, icon)) = out.copy_icon {
                    // Icons are global objects: copy now, the app may destroy its own at any
                    // time (TRY-10).
                    // SAFETY: CopyIcon on a sign-extended handle; failure yields None.
                    let copy = unsafe { CopyIcon(HICON(icon as i32 as isize as *mut _)) }
                        .ok()
                        .map(|h| h.0 as usize as u64);
                    if let Some(old) = self.store.set_icon_copy(key, copy) {
                        destroy_copies(&[old]);
                    }
                }
                destroy_copies(&out.destroy);
                if out.changed {
                    (self.on_change)();
                }
            }
        }
        let explorer = forward(WM_COPYDATA, w, l).unwrap_or(0);
        LRESULT(isize::from(handled || explorer != 0))
    }
}

fn hwnd32(h: u32) -> HWND {
    HWND(h as i32 as isize as *mut core::ffi::c_void)
}

fn destroy_copies(copies: &[u64]) {
    for &c in copies {
        // SAFETY: copies were made by CopyIcon in this process.
        unsafe {
            let _ = DestroyIcon(HICON(c as usize as *mut _));
        }
    }
}

unsafe extern "system" fn host_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_COPYDATA => with(|s| s.on_copydata(w, l)).unwrap_or(LRESULT(0)),
        WM_TIMER if w.0 == TIMER_CHECK => {
            with(|s| s.tick());
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGING => {
            // TRY-01: never visible.
            // SAFETY: lParam points to the WINDOWPOS being changed.
            if let Some(p) = unsafe { (l.0 as *mut WINDOWPOS).as_mut() } {
                p.flags &= !SWP_SHOWWINDOW;
            }
            LRESULT(0)
        }
        _ => {
            let taskbar_created = with(|s| s.taskbar_created).unwrap_or(0);
            if m == taskbar_created && m != 0 {
                // Explorer restarted: re-assert our order and its taskband value now.
                with(|s| {
                    s.keep_first();
                    s.sync_taskband();
                });
                return LRESULT(0);
            }
            let forwardable = (WM_USER..REGISTERED_MESSAGE_BASE).contains(&m)
                || m == WM_COMMAND
                || m == WM_ACTIVATEAPP;
            if forwardable {
                return LRESULT(forward(m, w, l).unwrap_or(0) as isize);
            }
            // SAFETY: default handling.
            unsafe { msgloop::default_proc(h, m, w, l) }
        }
    }
}

unsafe extern "system" fn notify_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: default handling.
    unsafe { msgloop::default_proc(h, m, w, l) }
}

/// Create the host and recall icons (TRY-01, TRY-20). `on_change` runs when the icon set or
/// any icon changed.
pub fn start(on_change: impl Fn() + 'static) -> windows::core::Result<()> {
    msgloop::register_class(HOST_CLASS, Some(host_proc));
    msgloop::register_class(NOTIFY_CLASS, Some(notify_proc));
    let host_name = WideString::new(HOST_CLASS);
    let notify_name = WideString::new(NOTIFY_CLASS);
    // SAFETY: registered classes; strings outlive the calls.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            host_name.as_pcwstr(),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(msgloop::instance()),
            None,
        )?
    };
    // SAFETY: as above, child of the host.
    unsafe {
        CreateWindowExW(
            Default::default(),
            notify_name.as_pcwstr(),
            None,
            WS_CHILD,
            0,
            0,
            0,
            0,
            Some(hwnd),
            None,
            Some(msgloop::instance()),
            None,
        )?;
    }
    let tc = WideString::new("TaskbarCreated");
    // SAFETY: valid string.
    let taskbar_created = unsafe { RegisterWindowMessageW(tc.as_pcwstr()) };
    let host = Host {
        hwnd,
        store: TrayStore::default(),
        taskbar_created,
        recall_after: None,
        last_cleanup_ms: now_ms(),
        dbl: DoubleClickTracker::default(),
        on_change: Box::new(on_change),
    };
    host.keep_first();
    host.sync_taskband();
    let wait = other_mindoms_host(hwnd);
    HOST.with(|h| *h.borrow_mut() = Some(host));
    if wait {
        tracing::info!("previous tray host still present; recalling icons once it is gone");
        with(|s| s.recall_after = Some(now_ms() + 15_000));
    } else {
        with(|s| s.recall_icons());
    }
    // SAFETY: timer on our own window.
    unsafe {
        SetTimer(Some(hwnd), TIMER_CHECK, 200, None);
    }
    Ok(())
}

/// Destroy the host; hand icons back to Explorer unless the shell is restarting (TRY-21).
pub fn stop(restarting: bool) {
    let Some((hwnd, tc, copies)) = HOST.with(|h| {
        let mut h = h.borrow_mut();
        let host = h.take()?;
        let mut store = host.store;
        Some((host.hwnd, host.taskbar_created, store.clear()))
    }) else {
        return;
    };
    destroy_copies(&copies);
    // SAFETY: our own window.
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_CHECK);
        let _ = DestroyWindow(hwnd);
    }
    if !restarting {
        // SAFETY: broadcast without waiting.
        unsafe {
            let _ = SendNotifyMessageW(HWND_BROADCAST, tc, WPARAM(0), LPARAM(0));
        }
    }
}

/// Snapshot of the icons for drawing, oldest first, app-hidden ones excluded.
pub fn icons() -> Vec<TrayIcon> {
    with(|s| s.store.visible().into_iter().cloned().collect()).unwrap_or_default()
}

/// Send a click to an icon (TRY-11). `(x, y)` is the screen point the app should treat as the
/// click position: bottom centre of the icon.
pub fn click(key: IconKey, right: bool, x: i32, y: i32) {
    let Some(Some(icon)) = with(|s| {
        let icon = s.store.get(&key).cloned()?;
        // SAFETY: plain check.
        if !unsafe { IsWindow(Some(hwnd32(icon.hwnd))).as_bool() } {
            s.cleanup();
            return None;
        }
        Some(icon)
    }) else {
        return;
    };
    let kind = if right {
        Click::Right
    } else {
        // SAFETY: no arguments.
        let dbl = u64::from(unsafe { GetDoubleClickTime() });
        with(|s| s.dbl.left_click(key, now_ms(), dbl)).unwrap_or(Click::Left)
    };
    let target = hwnd32(icon.hwnd);
    // SAFETY: plain calls; posting never blocks.
    unsafe {
        let _ = AllowSetForegroundWindow(pid_of(target));
        for (msg, wp, lp) in click_messages(&icon, kind, x, y) {
            let _ = PostMessageW(Some(target), msg, WPARAM(wp), LPARAM(lp));
        }
    }
}

/// Program name for an icon's owner (TRY-30 fallback name).
pub fn program_name(icon: &TrayIcon) -> String {
    let exe = mindoms_common::win::process_image_path(pid_of(hwnd32(icon.hwnd)));
    exe.map(|p| {
        let s = p.to_string_lossy().into_owned();
        mindoms_common::apps::file_description(&s).unwrap_or_else(|| {
            p.file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
    })
    .unwrap_or_default()
}

/// Executable path of an icon's owner, for the "show in menu bar" preference (TRY-33).
pub fn program_path(icon: &TrayIcon) -> String {
    mindoms_common::win::process_image_path(pid_of(hwnd32(icon.hwnd)))
        .map(|p| p.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// The icon copy as an `HICON`.
pub fn hicon(icon: &TrayIcon) -> Option<HICON> {
    icon.icon_copy.map(|c| HICON(c as usize as *mut _))
}

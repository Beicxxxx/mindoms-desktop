//! Acting on apps: names, activation, hiding and quitting (APP-03, APP-30 to APP-32, COM-21).
//!
//! The "hidden" mark lives on the window itself as a window property, so the menu bar and the
//! Dock (separate processes) agree on it without extra messages.

use std::collections::HashMap;

use mindoms_core::apps::activate::{
    plan_activation, Activation, HiddenMarks, WinState, HIDE_GRACE_MS,
};
use mindoms_core::apps::identity::AppId;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, GetForegroundWindow, GetPropW,
    GetWindowThreadProcessId, PostMessageW, RemovePropW, SetForegroundWindow, SetPropW,
    SetWindowPos, ShowWindowAsync, HWND_TOP, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_RESTORE, SW_SHOWMINNOACTIVE, WM_CLOSE,
};

use crate::win::{hwnd_from_id, hwnd_id, now_ms, WideString};
use crate::windows_info::{app_id_of, app_windows, is_minimized, is_window, pid_of};

/// Window property holding the "hidden by Mindoms" time (APP-31).
pub const HIDDEN_PROP: &str = "Mindoms.Hidden";

// ---- Names (APP-03) ----------------------------------------------------------------------

/// "File description" from the executable's version information.
pub fn file_description(exe: &str) -> Option<String> {
    let path = WideString::new(exe);
    // SAFETY: buffers sized by the API; pointers returned by VerQueryValueW point into `data`.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_pcwstr(), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(path.as_pcwstr(), None, size, data.as_mut_ptr().cast()).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let tr = WideString::new(r"\VarFileInfo\Translation");
        let mut langs: Vec<(u16, u16)> = Vec::new();
        if VerQueryValueW(data.as_ptr().cast(), tr.as_pcwstr(), &mut ptr, &mut len).as_bool()
            && len >= 4
        {
            let pairs = std::slice::from_raw_parts(ptr as *const u16, (len / 2) as usize);
            langs.extend(pairs.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])));
        }
        langs.extend([(0x0409, 0x04B0), (0x0409, 0x04E4), (0x0804, 0x04B0)]);
        for (lang, cp) in langs {
            let key = WideString::new(format!(
                r"\StringFileInfo\{lang:04x}{cp:04x}\FileDescription"
            ));
            if VerQueryValueW(data.as_ptr().cast(), key.as_pcwstr(), &mut ptr, &mut len).as_bool()
                && len > 1
            {
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(
                    ptr as *const u16,
                    (len - 1) as usize,
                ));
                let s = s.trim().to_owned();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}

/// Display name of a packaged or AUMID app from the system app list.
pub fn aumid_display_name(aumid: &str) -> Option<String> {
    let parsing = HSTRING::from(format!("shell:AppsFolder\\{aumid}"));
    // SAFETY: COM is initialised by the caller's thread; the returned string is freed below.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&parsing, None).ok()?;
        let name: PWSTR = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let s = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        s.filter(|s| !s.is_empty())
    }
}

/// App name by APP-03: system app list name for AUMID apps, file description, then file stem.
pub fn display_name(id: &AppId, exe: Option<&str>, file_manager_name: &str) -> String {
    match id {
        AppId::FileManager => file_manager_name.to_owned(),
        AppId::Aumid(a) => aumid_display_name(a)
            .or_else(|| exe.and_then(file_description))
            .unwrap_or_else(|| a.rsplit('!').next().unwrap_or(a).to_owned()),
        AppId::Exe(path) => {
            let exe = exe.unwrap_or(path);
            file_description(exe).unwrap_or_else(|| {
                std::path::Path::new(exe)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
        }
    }
}

// ---- Windows of an app --------------------------------------------------------------------

/// App windows grouped by app, each group topmost first; groups in z-order of their top window.
pub fn windows_by_app() -> Vec<(AppId, Vec<HWND>)> {
    let mut order: Vec<AppId> = Vec::new();
    let mut map: HashMap<AppId, Vec<HWND>> = HashMap::new();
    for h in app_windows() {
        let Some(id) = app_id_of(h) else {
            continue;
        };
        if !map.contains_key(&id) {
            order.push(id.clone());
        }
        map.entry(id).or_default().push(h);
    }
    order
        .into_iter()
        .map(|id| {
            let w = map.remove(&id).unwrap_or_default();
            (id, w)
        })
        .collect()
}

pub fn windows_of(id: &AppId) -> Vec<HWND> {
    windows_by_app()
        .into_iter()
        .find(|(a, _)| a == id)
        .map(|(_, w)| w)
        .unwrap_or_default()
}

// ---- Hidden marks (APP-31) ------------------------------------------------------------------

fn prop_name() -> WideString {
    WideString::new(HIDDEN_PROP)
}

pub fn hidden_since(h: HWND) -> Option<u64> {
    let name = prop_name();
    // SAFETY: reads a property; null means absent.
    let v = unsafe { GetPropW(h, name.as_pcwstr()) };
    (!v.0.is_null()).then_some(v.0 as usize as u64)
}

fn set_hidden(h: HWND, now: u64) {
    let name = prop_name();
    // SAFETY: stores an integer as the property value; never dereferenced.
    unsafe {
        let _ = SetPropW(
            h,
            name.as_pcwstr(),
            Some(HANDLE(now.max(1) as usize as *mut core::ffi::c_void)),
        );
    }
}

pub fn clear_hidden(h: HWND) {
    let name = prop_name();
    // SAFETY: removes our own property.
    unsafe {
        let _ = RemovePropW(h, name.as_pcwstr());
    }
}

/// Current marks among `wins`; marks of windows the user restored some other way are removed
/// (after the 1.5 s grace period).
pub fn hidden_marks(wins: &[HWND]) -> HiddenMarks {
    let now = now_ms();
    let mut marks = HiddenMarks::default();
    for &h in wins {
        if let Some(t) = hidden_since(h) {
            if now.saturating_sub(t) >= HIDE_GRACE_MS && !is_minimized(h) {
                clear_hidden(h);
            } else {
                marks.mark(hwnd_id(h), t);
            }
        }
    }
    marks
}

pub fn is_hidden(h: HWND) -> bool {
    hidden_since(h).is_some()
}

// ---- Foreground (COM-21) ---------------------------------------------------------------------

/// Make `h` the foreground window, using the documented foreground-lock workaround when the
/// direct request fails.
pub fn bring_to_front(h: HWND) -> bool {
    // SAFETY: plain window calls; thread input is detached again before returning.
    unsafe {
        if is_minimized(h) {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        if SetForegroundWindow(h).as_bool() {
            return true;
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        let attached =
            fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, true).as_bool();
        let _ = AllowSetForegroundWindow(pid_of(h));
        let _ = BringWindowToTop(h);
        let ok = SetForegroundWindow(h).as_bool();
        if attached {
            let _ = AttachThreadInput(me, fg_thread, false);
        }
        ok
    }
}

fn raise_no_activate(h: HWND) {
    // SAFETY: async positioning never blocks on the target.
    unsafe {
        let _ = SetWindowPos(
            h,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}

// ---- Activate, hide, quit ---------------------------------------------------------------------

/// What [`activate`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activated {
    /// The app has no windows: the caller starts it.
    NeedsLaunch,
    Done,
}

/// Activate an app by APP-30.
pub fn activate(id: &AppId) -> Activated {
    let wins = windows_of(id);
    let states: Vec<WinState> = wins
        .iter()
        .enumerate()
        .map(|(z, &h)| WinState {
            id: hwnd_id(h),
            minimized: is_minimized(h),
            z: z as u32,
            // Topmost first, so a higher z index means less recently used.
            last_active: (wins.len() - z) as u64,
        })
        .collect();
    let marks = hidden_marks(&wins);
    match plan_activation(&states, &marks) {
        Activation::Launch => return Activated::NeedsLaunch,
        Activation::RestoreHidden(ids) => {
            let n = ids.len();
            for (i, id) in ids.into_iter().enumerate() {
                let h = hwnd_from_id(id);
                clear_hidden(h);
                if i + 1 == n {
                    bring_to_front(h);
                } else {
                    // SAFETY: async restore without activation.
                    unsafe {
                        let _ = ShowWindowAsync(h, SW_RESTORE);
                    }
                    raise_no_activate(h);
                }
            }
        }
        Activation::RestoreMostRecent(id) => {
            bring_to_front(hwnd_from_id(id));
        }
        Activation::RaiseAll(ids) => {
            let n = ids.len();
            for (i, id) in ids.into_iter().enumerate() {
                let h = hwnd_from_id(id);
                if i + 1 == n {
                    bring_to_front(h);
                } else {
                    raise_no_activate(h);
                }
            }
        }
    }
    Activated::Done
}

/// Hide an app (APP-31): minimize without activation, mark hidden, then give the foreground to
/// the next app's window.
pub fn hide(id: &AppId) {
    let now = now_ms();
    for h in windows_of(id) {
        if !is_minimized(h) {
            set_hidden(h, now);
            // SAFETY: async minimize without activating anything.
            unsafe {
                let _ = ShowWindowAsync(h, SW_SHOWMINNOACTIVE);
            }
        }
    }
    let next = windows_by_app()
        .into_iter()
        .filter(|(a, _)| a != id)
        .flat_map(|(_, w)| w)
        .find(|&h| !is_minimized(h) && !is_hidden(h));
    if let Some(h) = next {
        bring_to_front(h);
    }
}

/// "Hide Others".
pub fn hide_others(keep: &AppId) {
    let now = now_ms();
    for (id, wins) in windows_by_app() {
        if &id == keep {
            continue;
        }
        for h in wins {
            if !is_minimized(h) {
                set_hidden(h, now);
                // SAFETY: as in `hide`.
                unsafe {
                    let _ = ShowWindowAsync(h, SW_SHOWMINNOACTIVE);
                }
            }
        }
    }
}

/// "Show All": restore every hidden window without changing the foreground.
pub fn show_all() {
    for (_, wins) in windows_by_app() {
        for h in wins {
            if is_hidden(h) {
                clear_hidden(h);
                // SAFETY: async restore; SW_SHOWNOACTIVATE keeps the foreground.
                unsafe {
                    let _ = ShowWindowAsync(
                        h,
                        windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE,
                    );
                }
            }
        }
    }
}

/// Quit politely (APP-32): ask every window to close. Never ends a process; the file manager
/// cannot quit.
pub fn quit(id: &AppId) {
    if *id == AppId::FileManager {
        return;
    }
    for h in windows_of(id) {
        if is_window(h) {
            // SAFETY: posting never blocks.
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

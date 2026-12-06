//! Facts and side effects on Windows itself: monitors, the Windows taskbars, the multi-monitor
//! taskbar setting, work areas and Explorer (spec 02, SUP-32, SUP-34).

use std::ffi::c_void;
use std::time::Duration;

use mindoms_common::win::{hwnd_from_id, hwnd_id, process_image_path, OwnedHandle, WideString};
use mindoms_common::windows_info::{
    class_name, is_desktop_or_taskbar, is_maximized, is_mindoms_process, is_shell_window,
    is_visible, pid_of, to_rect, top_level_windows,
};
use mindoms_core::geometry::Rect;
use windows::core::BOOL;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, FILETIME, HWND, LPARAM, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD,
    RRF_RT_REG_DWORD,
};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetShellWindow, SendMessageTimeoutW, ShowWindowAsync, SystemParametersInfoW, HWND_BROADCAST,
    MONITORINFOF_PRIMARY, SMTO_ABORTIFHUNG, SPIF_SENDCHANGE, SPI_SETCURSORS, SPI_SETWORKAREA,
    SW_HIDE, SW_SHOWNA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_SETTINGCHANGE,
};

// ----------------------------------------------------------------------------------------------
// Monitors

/// One display monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    /// Device name such as `\\.\DISPLAY1`: the key components use in `Reserve` messages.
    pub device: String,
    pub rect: Rect,
    pub work: Rect,
    pub primary: bool,
}

unsafe extern "system" fn monitor_cb(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the Vec passed by `monitors`, alive for the enumeration.
    let out = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
    if let Some(info) = monitor_info(m) {
        out.push(info);
    }
    BOOL(1)
}

/// Facts about one monitor handle.
pub fn monitor_info(m: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: cbSize announces the extended structure.
    let ok = unsafe { GetMonitorInfoW(m, &mut info.monitorInfo as *mut MONITORINFO) };
    if !ok.as_bool() {
        return None;
    }
    Some(Monitor {
        device: mindoms_common::win::from_wide(&info.szDevice),
        rect: to_rect(info.monitorInfo.rcMonitor),
        work: to_rect(info.monitorInfo.rcWork),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

/// All monitors now attached.
pub fn monitors() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = Vec::new();
    // SAFETY: the callback only touches `v` during the call.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(monitor_cb),
            LPARAM(&mut v as *mut Vec<Monitor> as isize),
        );
    }
    v
}

// ----------------------------------------------------------------------------------------------
// Windows taskbars (TBW-01)

/// Whether `h` is a real Windows taskbar: Explorer's class, not in a Mindoms process (the tray
/// host in the menu bar process uses the same class, TRY-01).
pub fn is_windows_taskbar(h: HWND) -> bool {
    matches!(
        class_name(h).as_str(),
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) && !is_mindoms_process(pid_of(h))
}

/// Every Windows taskbar now present. Always enumerated afresh: Explorer may have restarted
/// since the last call, and old handles are then dead (SUP-32 step 2).
pub fn taskbars() -> Vec<HWND> {
    top_level_windows()
        .into_iter()
        .filter(|&h| is_windows_taskbar(h))
        .collect()
}

/// Hide every visible Windows taskbar without waiting for Explorer (TBW-01: asynchronous).
/// Returns how many were hidden.
pub fn hide_taskbars() -> usize {
    let mut n = 0;
    for h in taskbars() {
        if is_visible(h) {
            // SAFETY: async show never blocks on the target thread.
            unsafe {
                let _ = ShowWindowAsync(h, SW_HIDE);
            }
            n += 1;
        }
    }
    n
}

/// Hide one window if it is a Windows taskbar (called from the show-event hook).
pub fn hide_if_taskbar(h: HWND) -> bool {
    if is_windows_taskbar(h) {
        // SAFETY: as above.
        unsafe {
            let _ = ShowWindowAsync(h, SW_HIDE);
        }
        true
    } else {
        false
    }
}

/// Show every Windows taskbar without activating it (SUP-32 step 2).
pub fn show_taskbars() {
    for h in taskbars() {
        // SAFETY: async show never blocks on the target thread.
        unsafe {
            let _ = ShowWindowAsync(h, SW_SHOWNA);
        }
    }
}

// ----------------------------------------------------------------------------------------------
// "Show my taskbar on all displays" (TBW-02)

const ADVANCED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const MM_VALUE: &str = "MMTaskbarEnabled";

/// Current value, `None` when it does not exist.
pub fn read_mm_taskbar() -> Option<u32> {
    let key = WideString::new(ADVANCED_KEY);
    let val = WideString::new(MM_VALUE);
    let mut data: u32 = 0;
    let mut size = 4u32;
    // SAFETY: `data` holds a DWORD; `size` matches.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_pcwstr(),
            val.as_pcwstr(),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    (r == ERROR_SUCCESS).then_some(data)
}

/// Write the value, or delete it with `None`.
pub fn write_mm_taskbar(value: Option<u32>) -> bool {
    let key = WideString::new(ADVANCED_KEY);
    let val = WideString::new(MM_VALUE);
    // SAFETY: valid strings; the data pointer covers 4 bytes.
    let r = unsafe {
        match value {
            Some(v) => RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_pcwstr(),
                val.as_pcwstr(),
                REG_DWORD.0,
                Some(&v as *const u32 as *const c_void),
                4,
            ),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_pcwstr(), val.as_pcwstr()),
        }
    };
    r == ERROR_SUCCESS || (value.is_none() && r == ERROR_FILE_NOT_FOUND)
}

/// Tell Explorer to re-read taskbar settings, the same notice Settings sends (TBW-02 step 3).
/// Runs on its own thread with a timeout so a hung Explorer cannot block the caller.
pub fn notify_tray_settings() -> std::thread::JoinHandle<()> {
    std::thread::spawn(|| {
        let text = WideString::new("TraySettings");
        // SAFETY: the string outlives the call; "abort if hung" plus timeout bounds the wait.
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(text.as_pcwstr().0 as isize),
                SMTO_ABORTIFHUNG,
                3000,
                None,
            );
        }
    })
}

// ----------------------------------------------------------------------------------------------
// Work area (TBW-11)

fn to_win_rect(r: Rect) -> RECT {
    RECT {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

/// Set the work area of the monitor containing `area`. `broadcast` only at restore (TBW-11:
/// never while running, or Explorer recomputes and the two fight).
pub fn set_work_area(area: Rect, broadcast: bool) -> bool {
    let mut r = to_win_rect(area);
    let flags = if broadcast {
        SPIF_SENDCHANGE
    } else {
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)
    };
    // SAFETY: SPI_SETWORKAREA reads one RECT.
    unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some(&mut r as *mut RECT as *mut c_void),
            flags,
        )
        .is_ok()
    }
}

/// Visible, maximized, non-shell windows that must hear about a work-area change (TBW-11).
pub fn maximized_windows() -> Vec<u64> {
    top_level_windows()
        .into_iter()
        .filter(|&h| {
            is_visible(h) && is_maximized(h) && !is_shell_window(h) && !is_desktop_or_taskbar(h)
        })
        .map(hwnd_id)
        .collect()
}

/// Send each window the work-area notice, 200 ms each, "abort if hung", off the caller's thread.
pub fn notify_work_area(windows: Vec<u64>) {
    if windows.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for id in windows {
            // SAFETY: a stale handle simply fails.
            unsafe {
                let _ = SendMessageTimeoutW(
                    hwnd_from_id(id),
                    WM_SETTINGCHANGE,
                    WPARAM(SPI_SETWORKAREA.0 as usize),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    200,
                    None,
                );
            }
        }
    });
}

// ----------------------------------------------------------------------------------------------
// Explorer (SUP-34)

struct ProcessEntry {
    pid: u32,
    exe: String,
}

fn processes() -> Vec<ProcessEntry> {
    let mut out = Vec::new();
    // SAFETY: snapshot handle is closed by OwnedHandle; entry has its size set.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let snap = OwnedHandle(snap);
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap.0, &mut e).is_ok();
        while ok {
            out.push(ProcessEntry {
                pid: e.th32ProcessID,
                exe: mindoms_common::win::from_wide(&e.szExeFile).to_ascii_lowercase(),
            });
            ok = Process32NextW(snap.0, &mut e).is_ok();
        }
    }
    out
}

fn explorer_pids() -> Vec<u32> {
    processes()
        .into_iter()
        .filter(|p| p.exe == "explorer.exe")
        .map(|p| p.pid)
        .collect()
}

fn filetime_ms(t: FILETIME) -> u64 {
    ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) / 10_000
}

fn process_age_ms(pid: u32) -> Option<u64> {
    // SAFETY: limited query handle, closed by OwnedHandle; out structs are valid.
    unsafe {
        let h = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let (mut c, mut e, mut k, mut u) = Default::default();
        GetProcessTimes(h.0, &mut c, &mut e, &mut k, &mut u).ok()?;
        let now = GetSystemTimeAsFileTime();
        Some(filetime_ms(now).saturating_sub(filetime_ms(c)))
    }
}

/// End "half-dead" Explorer processes before starting a new one (SUP-34 pitfall): they own
/// desktop-related windows but are not the shell, show no visible window, and are older than
/// 10 seconds. Returns how many were ended.
pub fn end_half_dead_explorers() -> usize {
    // SAFETY: no arguments.
    let shell = unsafe { GetShellWindow() };
    let shell_pid = if shell.0.is_null() { 0 } else { pid_of(shell) };
    let windows = top_level_windows();
    let mut ended = 0;
    for pid in explorer_pids() {
        if pid == shell_pid {
            continue;
        }
        let mine: Vec<HWND> = windows
            .iter()
            .copied()
            .filter(|&h| pid_of(h) == pid)
            .collect();
        let desktopish = mine.iter().any(|&h| {
            matches!(
                class_name(h).as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            )
        });
        let any_visible = mine.iter().any(|&h| is_visible(h));
        let old = process_age_ms(pid).is_some_and(|a| a > 10_000);
        if desktopish && !any_visible && old {
            // SAFETY: handle closed by OwnedHandle.
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                    let h = OwnedHandle(h);
                    if TerminateProcess(h.0, 1).is_ok() {
                        tracing::warn!("ended unresponsive explorer.exe (pid {pid})");
                        ended += 1;
                    }
                }
            }
        }
    }
    ended
}

/// Whether Explorer is the running shell (it owns the shell window or any taskbar).
pub fn explorer_running() -> bool {
    // SAFETY: no arguments.
    let shell = unsafe { GetShellWindow() };
    let owner_is_explorer = |h: HWND| {
        process_image_path(pid_of(h))
            .and_then(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
            })
            .is_some_and(|n| n == "explorer.exe")
    };
    (!shell.0.is_null() && owner_is_explorer(shell)) || !taskbars().is_empty()
}

/// Start Explorer if it is not running (SUP-33 step 3, SUP-34 step 3). Never starts a second
/// one: an extra instance only opens a folder window.
pub fn ensure_explorer() {
    if explorer_running() {
        return;
    }
    end_half_dead_explorers();
    if explorer_running() {
        return;
    }
    let mut buf = [0u16; 260];
    // SAFETY: valid buffer.
    let n = unsafe { GetWindowsDirectoryW(Some(&mut buf)) } as usize;
    let dir = mindoms_common::win::path_from_wide(&buf[..n.min(buf.len())]);
    let exe = dir.join("explorer.exe");
    match std::process::Command::new(&exe).spawn() {
        Ok(_) => tracing::info!("started {}", exe.display()),
        Err(e) => tracing::error!("cannot start {}: {e}", exe.display()),
    }
    // Give Explorer a moment to create its taskbar so a following "show" finds it.
    for _ in 0..30 {
        if !taskbars().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Make Windows reload the user's cursor scheme (SUP-34: undo any temporary cursor change).
pub fn reload_cursors() {
    // SAFETY: SPI_SETCURSORS takes no buffer.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_SETCURSORS,
            0,
            None,
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
}

//! Reading facts about top-level windows for the app model (APP-01, APP-02, MB-10, TBW-20).

use mindoms_core::apps::identity::{app_id_for_window, AppId, WindowAppFacts};
use mindoms_core::apps::window_filter::{is_app_window, WindowFacts};
use mindoms_core::geometry::Rect;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win::{from_wide, process_image_path, OwnedHandle};

pub fn class_name(h: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: valid buffer.
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

pub fn title(h: HWND) -> String {
    let mut buf = vec![0u16; 512];
    // SAFETY: valid buffer.
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

pub fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: valid out pointer.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// A Mindoms window (any process): its class name has the Mindoms prefix.
pub fn is_shell_window(h: HWND) -> bool {
    class_name(h).starts_with(crate::WINDOW_CLASS_PREFIX)
}

pub fn is_desktop_or_taskbar(h: HWND) -> bool {
    matches!(
        class_name(h).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) && !is_shell_window(h)
}

pub fn is_cloaked(h: HWND) -> bool {
    let mut v: u32 = 0;
    // SAFETY: DWMWA_CLOAKED writes a DWORD.
    unsafe {
        DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut u32 as *mut _, 4).is_ok() && v != 0
    }
}

pub fn to_rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// Window rectangle without the invisible resize borders and shadow (DK-63).
pub fn frame_bounds(h: HWND) -> Rect {
    let mut r = RECT::default();
    // SAFETY: writes a RECT.
    let ok = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
    };
    if !ok {
        // SAFETY: writes a RECT.
        unsafe {
            let _ = GetWindowRect(h, &mut r);
        }
    }
    to_rect(r)
}

pub fn window_rect(h: HWND) -> Rect {
    let mut r = RECT::default();
    // SAFETY: writes a RECT.
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    to_rect(r)
}

fn style(h: HWND) -> u32 {
    // SAFETY: plain query.
    unsafe { GetWindowLongPtrW(h, GWL_STYLE) as u32 }
}

fn ex_style(h: HWND) -> u32 {
    // SAFETY: plain query.
    unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 }
}

pub fn is_minimized(h: HWND) -> bool {
    // SAFETY: plain query.
    unsafe { IsIconic(h).as_bool() }
}

pub fn is_maximized(h: HWND) -> bool {
    // SAFETY: plain query.
    unsafe { IsZoomed(h).as_bool() }
}

pub fn is_visible(h: HWND) -> bool {
    // SAFETY: plain query.
    unsafe { IsWindowVisible(h).as_bool() }
}

pub fn is_window(h: HWND) -> bool {
    // SAFETY: plain query.
    unsafe { IsWindow(Some(h)).as_bool() }
}

pub fn owner(h: HWND) -> Option<HWND> {
    // SAFETY: plain query.
    unsafe { GetWindow(h, GW_OWNER).ok() }.filter(|o| !o.is_invalid())
}

pub fn root_owner(h: HWND) -> HWND {
    // SAFETY: plain query.
    let r = unsafe { GetAncestor(h, GA_ROOTOWNER) };
    if r.is_invalid() {
        h
    } else {
        r
    }
}

pub fn has_caption(h: HWND) -> bool {
    style(h) & WS_CAPTION.0 == WS_CAPTION.0
}

/// APP-01 facts for one window.
pub fn facts(h: HWND) -> WindowFacts {
    let ex = ex_style(h);
    WindowFacts {
        visible: is_visible(h),
        cloaked: is_cloaked(h),
        is_shell: is_shell_window(h),
        is_desktop_or_taskbar: is_desktop_or_taskbar(h),
        ex_appwindow: ex & WS_EX_APPWINDOW.0 != 0,
        ex_toolwindow: ex & WS_EX_TOOLWINDOW.0 != 0,
        ex_noactivate: ex & WS_EX_NOACTIVATE.0 != 0,
        has_owner: owner(h).is_some(),
        has_caption: has_caption(h),
        has_title: !title(h).trim().is_empty(),
    }
}

/// Whether `h` is an app window (APP-01).
pub fn is_app(h: HWND) -> bool {
    let f = facts(h);
    let mut chain = Vec::new();
    let mut cur = owner(h);
    let mut guard = 0;
    while let Some(o) = cur {
        chain.push(facts(o));
        cur = owner(o);
        guard += 1;
        if guard > 32 {
            break;
        }
    }
    is_app_window(&f, &chain)
}

/// Every top-level window, topmost first (EnumWindows order is z-order).
pub fn top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the Vec passed below, alive for the call.
        let v = unsafe { &mut *(l.0 as *mut Vec<HWND>) };
        v.push(h);
        BOOL(1)
    }
    let mut v: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes into `v`.
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// App windows, topmost first.
pub fn app_windows() -> Vec<HWND> {
    top_level_windows()
        .into_iter()
        .filter(|&h| is_app(h))
        .collect()
}

fn window_aumid(h: HWND) -> Option<String> {
    // SAFETY: COM must be initialised on this thread (callers do so at start).
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let v = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let p = PropVariantToStringAlloc(&v).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty())
    }
}

fn process_aumid(pid: u32) -> Option<String> {
    // SAFETY: limited-query handle, closed by OwnedHandle; buffer sized by the API contract.
    unsafe {
        let h = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut len: u32 = 0;
        let _ = GetApplicationUserModelId(h.0, &mut len, None);
        if len == 0 || len > 4096 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        let rc =
            GetApplicationUserModelId(h.0, &mut len, Some(windows::core::PWSTR(buf.as_mut_ptr())));
        (rc.0 == 0).then(|| from_wide(&buf))
    }
}

/// Executable path of the process owning `h`.
pub fn exe_of(h: HWND) -> Option<String> {
    process_image_path(pid_of(h)).map(|p| p.to_string_lossy().into_owned())
}

/// The app a window belongs to (APP-02).
pub fn app_id_of(h: HWND) -> Option<AppId> {
    let exe = exe_of(h);
    let is_explorer = exe
        .as_deref()
        .is_some_and(|e| e.to_lowercase().ends_with("\\explorer.exe"));
    let is_file_manager =
        class_name(h) == "CabinetWClass" || (is_explorer && is_desktop_or_taskbar(h));
    let waumid = window_aumid(h);
    let paumid = if waumid.is_none() {
        process_aumid(pid_of(h))
    } else {
        None
    };
    app_id_for_window(&WindowAppFacts {
        is_file_manager,
        window_aumid: waumid.as_deref(),
        process_aumid: paumid.as_deref(),
        exe_path: exe.as_deref(),
    })
}

/// Whether `pid` runs a Mindoms executable (its file name starts with `mindoms-`). Used to tell
/// the Mindoms tray host, which must use Explorer's taskbar class (TRY-01), from the real
/// Windows taskbar (TBW-01).
pub fn is_mindoms_process(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    process_image_path(pid)
        .and_then(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
        })
        .is_some_and(|n| n.starts_with("mindoms-"))
}

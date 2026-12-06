//! Shell windows: topmost tool windows that never take focus (COM-01).

use windows::core::Result;
use windows::Win32::Foundation::{HWND, LRESULT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SetWindowPos, HWND_TOPMOST, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use mindoms_common::msgloop;
use mindoms_common::win::WideString;

/// Extended styles of every shell surface.
pub const SHELL_EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(
    WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0 | WS_EX_NOREDIRECTIONBITMAP.0,
);

/// Create a hidden shell window of `class` (registered with `msgloop::register_class`).
pub fn create_shell_window(class: &str, x: i32, y: i32, w: i32, h: i32) -> Result<HWND> {
    let name = WideString::new(class);
    // SAFETY: registered class; strings outlive the call.
    unsafe {
        CreateWindowExW(
            SHELL_EX_STYLE,
            name.as_pcwstr(),
            name.as_pcwstr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(msgloop::instance()),
            None,
        )
    }
}

/// Answer to `WM_MOUSEACTIVATE`: never activate (COM-01 pitfall: the extended style alone is
/// not enough).
pub const fn mouse_activate() -> LRESULT {
    LRESULT(MA_NOACTIVATE as isize)
}

/// Put the window back on top without activating it.
pub fn raise_topmost(h: HWND) {
    // SAFETY: plain positioning call.
    unsafe {
        let _ = SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Effective DPI of the monitor the window is on.
pub fn dpi_of(h: HWND) -> u32 {
    // SAFETY: valid window.
    let d = unsafe { GetDpiForWindow(h) };
    if d == 0 {
        96
    } else {
        d
    }
}

//! Hidden windows and the main message loop shared by every Mindoms process.
//!
//! The loop wakes at least once a second even when no message arrives, and bumps the heartbeat
//! on every pass (SUP-21: the heartbeat comes from the loop itself, never from a low-priority
//! `WM_TIMER`, which continuous animation can starve).

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WAIT_FAILED, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, PostQuitMessage,
    RegisterClassExW, TranslateMessage, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE,
    QS_ALLINPUT, WINDOW_EX_STYLE, WM_QUIT, WNDCLASSEXW, WNDPROC, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::heartbeat::Heartbeat;
use crate::win::WideString;

/// Handle of the running executable.
pub fn instance() -> HINSTANCE {
    // SAFETY: a null module name returns the executable's own handle.
    unsafe {
        GetModuleHandleW(PCWSTR::null())
            .map(Into::into)
            .unwrap_or_default()
    }
}

/// Register `class` with `proc`. Registering the same class twice is harmless.
pub fn register_class(class: &str, proc: WNDPROC) {
    let name = WideString::new(class);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: proc,
        hInstance: instance(),
        lpszClassName: name.as_pcwstr(),
        ..Default::default()
    };
    // SAFETY: `wc` and the class name outlive the call; the system copies them.
    unsafe {
        RegisterClassExW(&wc);
    }
}

/// Where a hidden window lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hidden {
    /// Message-only window: found by class under `HWND_MESSAGE`, never receives broadcasts.
    MessageOnly,
    /// Invisible top-level tool window: receives broadcasts such as `WM_SETTINGCHANGE`,
    /// `WM_DISPLAYCHANGE`, `TaskbarCreated` and `WM_ENDSESSION`.
    TopLevel,
}

/// Create a hidden window of a class registered with [`register_class`].
pub fn create_hidden(class: &str, kind: Hidden) -> windows::core::Result<HWND> {
    let name = WideString::new(class);
    let (ex, parent) = match kind {
        Hidden::MessageOnly => (WINDOW_EX_STYLE(0), Some(HWND_MESSAGE)),
        Hidden::TopLevel => (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, None),
    };
    // SAFETY: the class is registered in this module; strings outlive the call.
    unsafe {
        CreateWindowExW(
            ex,
            name.as_pcwstr(),
            name.as_pcwstr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            parent,
            None,
            Some(instance()),
            None,
        )
    }
}

/// Run the message loop until `WM_QUIT`. `on_idle` runs on every pass (after the queue is
/// drained, and at least once a second). Returns the `WM_QUIT` exit code.
pub fn run(heartbeat: Option<&Heartbeat>, mut on_idle: impl FnMut()) -> i32 {
    let mut msg = MSG::default();
    loop {
        // SAFETY: plain message pumping on this thread.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return msg.wParam.0 as i32;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if let Some(hb) = heartbeat {
            hb.beat();
        }
        on_idle();
        // SAFETY: no handles; wait for input or one second.
        let r =
            unsafe { MsgWaitForMultipleObjectsEx(None, 1000, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if r == WAIT_FAILED {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// Ask the loop on this thread to stop.
pub fn quit(code: i32) {
    // SAFETY: no pointers.
    unsafe { PostQuitMessage(code) };
}

/// Default handling for messages a window procedure did not handle.
///
/// # Safety
/// Same contract as `DefWindowProcW`.
pub unsafe fn default_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: forwarded unchanged.
    unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, m, w, l) }
}

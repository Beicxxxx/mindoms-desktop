//! Small Win32 helpers.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// A null-terminated UTF-16 string.
pub struct WideString(Vec<u16>);

impl WideString {
    pub fn new(s: impl AsRef<std::ffi::OsStr>) -> Self {
        let mut v: Vec<u16> = s.as_ref().encode_wide().collect();
        v.push(0);
        Self(v)
    }

    pub fn as_pcwstr(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }

    pub fn as_pwstr(&mut self) -> PWSTR {
        PWSTR(self.0.as_mut_ptr())
    }

    /// Length without the terminator.
    pub fn len(&self) -> usize {
        self.0.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Convert a UTF-16 buffer (up to the first NUL) to a `String`.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Convert a UTF-16 buffer (up to the first NUL) to a path.
pub fn path_from_wide(buf: &[u16]) -> PathBuf {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    PathBuf::from(OsString::from_wide(&buf[..end]))
}

/// Owned kernel handle, closed on drop.
pub struct OwnedHandle(pub HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            // SAFETY: we own the handle and close it once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Full executable path of a process, opened with "limited query" rights only (P0X-10).
pub fn process_image_path(pid: u32) -> Option<PathBuf> {
    // SAFETY: plain FFI calls with valid arguments; the handle is closed by OwnedHandle.
    unsafe {
        let h = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut buf = vec![0u16; 32_768];
        let mut len = buf.len() as u32;
        QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
            .ok()?;
        Some(path_from_wide(&buf[..len as usize]))
    }
}

/// Window handle as the 64-bit id used by `mindoms-core`.
pub fn hwnd_id(h: HWND) -> u64 {
    h.0 as usize as u64
}

/// The `HWND` for a core window id.
pub fn hwnd_from_id(id: u64) -> HWND {
    HWND(id as usize as *mut core::ffi::c_void)
}

/// Executable directory of the running process.
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

/// Monotonic milliseconds since boot (unaffected by clock changes, spec README).
pub fn now_ms() -> u64 {
    // SAFETY: no arguments.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

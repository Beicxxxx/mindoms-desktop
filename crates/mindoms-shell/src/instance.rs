//! Single instance per user session (SUP-01) and waiting for other processes.

use mindoms_common::win::{OwnedHandle, WideString};
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
};

/// `Local\` names are per session already.
const MUTEX_NAME: &str = r"Local\Mindoms.Shell.Instance";

/// Held for the life of the supervisor.
pub struct InstanceLock(#[allow(dead_code)] OwnedHandle);

/// Take the lock. With `wait_ms > 0`, wait that long for another holder to release it (used
/// after a restart, when the old process may linger, SUP-01 edge case).
pub fn acquire(wait_ms: u32) -> Option<InstanceLock> {
    let name = WideString::new(MUTEX_NAME);
    // SAFETY: valid name; the handle is owned below.
    let h = unsafe { CreateMutexW(None, true, name.as_pcwstr()) }.ok()?;
    // SAFETY: reads this thread's last error, set by CreateMutexW.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let h = OwnedHandle(h);
    if !existed {
        return Some(InstanceLock(h));
    }
    if wait_ms == 0 {
        return None;
    }
    // SAFETY: valid handle.
    let r = unsafe { WaitForSingleObject(h.0, wait_ms) };
    (r == WAIT_OBJECT_0 || r == WAIT_ABANDONED).then_some(InstanceLock(h))
}

/// Wait for process `pid` to exit. Returns true when it has exited (or never existed).
pub fn wait_for_exit(pid: u32, wait_ms: u32) -> bool {
    // SAFETY: handle closed by OwnedHandle.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return true;
        };
        let h = OwnedHandle(h);
        WaitForSingleObject(h.0, wait_ms) == WAIT_OBJECT_0
    }
}

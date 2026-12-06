//! Heartbeat counter in shared memory (SUP-21).
//!
//! The component's main message loop increments the counter on every pass (at least once a
//! second thanks to a loop timeout, never via a low-priority `WM_TIMER`). The watchdog maps the
//! same section read-only and samples it.

use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
    FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;

use crate::win::WideString;

/// Session id of the current process.
pub fn session_id() -> u32 {
    let mut sid = 0;
    // SAFETY: valid out pointer.
    unsafe {
        let _ = ProcessIdToSessionId(std::process::id(), &mut sid);
    }
    sid
}

fn section_name(component: &str) -> WideString {
    WideString::new(mindoms_core::ipc::heartbeat_name(component, session_id()))
}

struct View {
    mapping: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

impl View {
    fn counter(&self) -> &AtomicU64 {
        // SAFETY: the view is at least 8 bytes, page-aligned, and lives as long as `self`.
        unsafe { &*(self.view.Value as *const AtomicU64) }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: both were obtained from the matching create/open calls.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.mapping);
        }
    }
}

// SAFETY: the view only exposes an AtomicU64.
unsafe impl Send for View {}
// SAFETY: as above.
unsafe impl Sync for View {}

/// Writer side, owned by the component.
pub struct Heartbeat(View);

impl Heartbeat {
    pub fn create(component: &str) -> windows::core::Result<Self> {
        let name = section_name(component);
        // SAFETY: page-file backed section of 8 bytes; the name buffer outlives the call.
        unsafe {
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                8,
                name.as_pcwstr(),
            )?;
            let view = MapViewOfFile(mapping, FILE_MAP_WRITE | FILE_MAP_READ, 0, 0, 8);
            if view.Value.is_null() {
                let _ = CloseHandle(mapping);
                return Err(windows::core::Error::from_thread());
            }
            Ok(Self(View { mapping, view }))
        }
    }

    /// Called from the main loop.
    pub fn beat(&self) {
        self.0.counter().fetch_add(1, Ordering::Relaxed);
    }
}

/// Reader side, used by the watchdog.
pub struct HeartbeatReader(View);

impl HeartbeatReader {
    pub fn open(component: &str) -> Option<Self> {
        let name = section_name(component);
        // SAFETY: as above, read-only.
        unsafe {
            let mapping = OpenFileMappingW(FILE_MAP_READ.0, false, name.as_pcwstr()).ok()?;
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 8);
            if view.Value.is_null() {
                let _ = CloseHandle(mapping);
                return None;
            }
            Some(Self(View { mapping, view }))
        }
    }

    pub fn value(&self) -> u64 {
        self.0.counter().load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_and_reader_share_the_counter() {
        let name = format!("test-{}", std::process::id());
        let hb = Heartbeat::create(&name).unwrap();
        let r = HeartbeatReader::open(&name).unwrap();
        let a = r.value();
        hb.beat();
        hb.beat();
        assert_eq!(r.value(), a + 2);
    }
}

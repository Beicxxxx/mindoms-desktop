//! Local time, as the menu bar clock and the log need it.

use mindoms_core::clock::LocalTime;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// The current local time.
pub fn local_now() -> LocalTime {
    // SAFETY: GetLocalTime only writes the returned struct.
    let st: SYSTEMTIME = unsafe { GetLocalTime() };
    LocalTime {
        year: st.wYear,
        month: st.wMonth as u8,
        day: st.wDay as u8,
        weekday: st.wDayOfWeek as u8,
        hour: st.wHour as u8,
        minute: st.wMinute as u8,
        second: st.wSecond as u8,
    }
}

/// `2026-12-05 17:45:09.123` in local time, for log lines (COM-40).
pub fn log_timestamp() -> String {
    // SAFETY: as above.
    let st: SYSTEMTIME = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
    )
}

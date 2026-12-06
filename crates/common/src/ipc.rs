//! Messages between Mindoms processes, carried by `WM_COPYDATA` between hidden message windows.
//!
//! Each process creates a message-only window whose class is one of the names below. A sender
//! finds the receiver by class and sends the encoded [`Message`] with a timeout and "abort if
//! hung", so a hung receiver never blocks the sender (SUP-21 known pitfall).

use mindoms_core::ipc::Message;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, SendMessageTimeoutW, HWND_MESSAGE, SMTO_ABORTIFHUNG, SMTO_NORMAL, WM_COPYDATA,
};

use crate::win::WideString;

/// `COPYDATASTRUCT::dwData` tag: "MDMS".
pub const COPYDATA_TAG: usize = 0x4D44_4D53;

/// Message window class of the supervisor.
pub const SHELL_CLASS: &str = "Mindoms.Shell.Message";
/// Message window class of a component (`Mindoms.<stem>.Message`).
pub fn component_class(stem: &str) -> String {
    format!("Mindoms.{stem}.Message")
}

/// Find the message window of `class` in this session.
pub fn find(class: &str) -> Option<HWND> {
    let c = WideString::new(class);
    // SAFETY: valid class string; HWND_MESSAGE searches message-only windows.
    unsafe { FindWindowExW(Some(HWND_MESSAGE), None, c.as_pcwstr(), None).ok() }
}

/// Send `msg` to `target`, waiting at most `timeout_ms`. Returns whether it was delivered and
/// the receiver answered non-zero.
pub fn send_to(target: HWND, msg: &Message, timeout_ms: u32) -> bool {
    let bytes = msg.encode().into_bytes();
    let cds = COPYDATASTRUCT {
        dwData: COPYDATA_TAG,
        cbData: bytes.len() as u32,
        lpData: bytes.as_ptr() as *mut _,
    };
    let mut result = 0usize;
    // SAFETY: `cds` and `bytes` outlive the synchronous call.
    let r = unsafe {
        SendMessageTimeoutW(
            target,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const _ as isize),
            SMTO_NORMAL | SMTO_ABORTIFHUNG,
            timeout_ms,
            Some(&mut result),
        )
    };
    r.0 != 0 && result != 0
}

/// Send `msg` to the window of `class`, if it exists.
pub fn send(class: &str, msg: &Message, timeout_ms: u32) -> bool {
    find(class).is_some_and(|h| send_to(h, msg, timeout_ms))
}

/// Decode a `WM_COPYDATA` `lParam` sent by [`send_to`]. Returns `None` for other senders.
///
/// # Safety
/// `lparam` must be the `lParam` of a `WM_COPYDATA` message being handled right now.
pub unsafe fn decode_copydata(lparam: LPARAM) -> Option<Message> {
    // SAFETY: guaranteed by the caller for the duration of the message.
    let cds = unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref()? };
    if cds.dwData != COPYDATA_TAG || cds.lpData.is_null() || cds.cbData > 64 * 1024 {
        return None;
    }
    // SAFETY: the sender provided cbData readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
    Message::decode(std::str::from_utf8(bytes).ok()?)
}

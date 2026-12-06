//! Light and dark appearance (MB-03).

use std::ffi::c_void;

use mindoms_common::win::WideString;
use mindoms_core::settings::Appearance;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

fn read_dword(value: &str) -> Option<u32> {
    let key = WideString::new(PERSONALIZE);
    let val = WideString::new(value);
    let mut data = 0u32;
    let mut size = 4u32;
    // SAFETY: DWORD buffer of matching size.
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

/// Whether Windows' shell surfaces (taskbar, Start) use dark mode. The menu bar and Dock follow
/// this one, as macOS shell chrome follows the system appearance.
pub fn system_is_dark() -> bool {
    read_dword("SystemUsesLightTheme").is_some_and(|v| v == 0)
}

/// Effective dark mode for an appearance setting.
pub fn is_dark(appearance: Appearance) -> bool {
    match appearance {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::Auto => system_is_dark(),
    }
}

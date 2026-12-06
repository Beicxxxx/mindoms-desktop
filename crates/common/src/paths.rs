//! Where Mindoms keeps its files.
//!
//! Everything lives in `%APPDATA%\Mindoms` (COM-10: the user's roaming profile). Logs go to
//! `%LOCALAPPDATA%\Mindoms\Logs` because they are machine-specific.

use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
};

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: SHGetKnownFolderPath returns a CoTaskMem string that we free after copying.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// `%APPDATA%\Mindoms`.
pub fn data_dir() -> PathBuf {
    known_folder(&FOLDERID_RoamingAppData)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir)
        .join("Mindoms")
}

/// `%LOCALAPPDATA%\Mindoms\Logs`.
pub fn log_dir() -> PathBuf {
    known_folder(&FOLDERID_LocalAppData)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir)
        .join("Mindoms")
        .join("Logs")
}

pub fn settings_file() -> PathBuf {
    data_dir().join(mindoms_core::settings::FILE_NAME)
}

pub fn pinned_file() -> PathBuf {
    data_dir().join(mindoms_core::apps::pinned::FILE_NAME)
}

pub fn state_file() -> PathBuf {
    data_dir().join(mindoms_core::taskbar::STATE_FILE)
}

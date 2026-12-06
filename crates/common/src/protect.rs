//! Windows side of the protected-folder rule (DK-40, P0X-01): the [`PathEnv`] that normalizes
//! paths and lists protected folders, and the only functions in Mindoms that move items to the
//! Recycle Bin or empty it. Every delete entry point must go through [`recycle`].

use std::path::PathBuf;

use mindoms_core::protect::{self, PathEnv, Verdict};
use windows::core::GUID;
use windows::Win32::Foundation::{GENERIC_ACCESS_RIGHTS, HWND};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFinalPathNameByHandleW, GetLogicalDrives, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_NAME_NORMALIZED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    GETFINALPATHNAMEBYHANDLE_FLAGS, OPEN_EXISTING, VOLUME_NAME_DOS,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

use crate::win::{OwnedHandle, WideString};

const KNOWN_FOLDERS: &[&GUID] = &[
    &FOLDERID_Profile,
    &FOLDERID_UserProfiles,
    &FOLDERID_Desktop,
    &FOLDERID_Documents,
    &FOLDERID_Downloads,
    &FOLDERID_Pictures,
    &FOLDERID_Music,
    &FOLDERID_Videos,
    &FOLDERID_Favorites,
    &FOLDERID_Contacts,
    &FOLDERID_SavedGames,
    &FOLDERID_Links,
    &FOLDERID_SavedSearches,
    &FOLDERID_Objects3D,
    &FOLDERID_SkyDrive,
    &FOLDERID_RoamingAppData,
    &FOLDERID_LocalAppData,
    &FOLDERID_LocalAppDataLow,
    &FOLDERID_Windows,
    &FOLDERID_ProgramFiles,
    &FOLDERID_ProgramFilesX86,
    &FOLDERID_ProgramData,
    &FOLDERID_Public,
    &FOLDERID_PublicDesktop,
    &FOLDERID_PublicDocuments,
    &FOLDERID_PublicDownloads,
    &FOLDERID_PublicMusic,
    &FOLDERID_PublicPictures,
    &FOLDERID_PublicVideos,
];

fn known_folder(id: &GUID, flags: KNOWN_FOLDER_FLAG) -> Option<String> {
    // SAFETY: the returned CoTaskMem string is copied and freed.
    unsafe {
        let p = SHGetKnownFolderPath(id, flags, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty())
    }
}

/// The real Windows environment.
pub struct WinPathEnv;

impl PathEnv for WinPathEnv {
    fn normalize(&self, path: &str) -> Result<String, String> {
        let w = WideString::new(path);
        // SAFETY: opening with no access rights only to query the final path; handle is closed.
        unsafe {
            let h = CreateFileW(
                w.as_pcwstr(),
                GENERIC_ACCESS_RIGHTS(0).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
            .map_err(|e| format!("cannot open {path}: {}", e.message()))?;
            let h = OwnedHandle(h);
            let mut buf = vec![0u16; 32_768];
            let n = GetFinalPathNameByHandleW(
                h.0,
                &mut buf,
                GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
            );
            if n == 0 || n as usize >= buf.len() {
                return Err(format!("cannot resolve {path}"));
            }
            Ok(String::from_utf16_lossy(&buf[..n as usize]))
        }
    }

    fn protected_folders(&self) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for id in KNOWN_FOLDERS {
            for flags in [
                KF_FLAG_DEFAULT,
                KF_FLAG_DEFAULT_PATH | KF_FLAG_NOT_PARENT_RELATIVE,
            ] {
                if let Some(p) = known_folder(id, flags) {
                    if let Ok(real) = self.normalize(&p) {
                        out.push(real);
                    }
                    out.push(p);
                }
            }
        }
        for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
            if let Some(v) = std::env::var_os(var) {
                out.push(v.to_string_lossy().into_owned());
            }
        }
        // The Recycle Bin folder on every drive.
        // SAFETY: no arguments.
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26u32 {
            if mask & (1 << i) != 0 {
                let letter = (b'A' + i as u8) as char;
                out.push(format!("{letter}:\\$Recycle.Bin"));
            }
        }
        if out.is_empty() {
            return Err("no known folders could be read".into());
        }
        Ok(out)
    }
}

/// Outcome of a recycle request.
#[derive(Debug, Default)]
pub struct RecycleReport {
    pub recycled: Vec<String>,
    /// Items not touched, with the reason (shown to the user in one notice).
    pub skipped: Vec<(String, Verdict)>,
    pub error: Option<String>,
}

/// Move items to the Recycle Bin, skipping protected ones (DK-40, DK-41, P0X-01).
pub fn recycle(paths: &[String], owner: Option<HWND>) -> RecycleReport {
    let env = WinPathEnv;
    let mut report = RecycleReport::default();
    let mut allowed = Vec::new();
    for (p, v) in protect::check_all(paths, &env) {
        if v.may_delete() {
            allowed.push(p.to_owned());
        } else {
            tracing::info!("not recycling protected item {p}: {v:?}");
            report.skipped.push((p.to_owned(), v));
        }
    }
    if allowed.is_empty() {
        return report;
    }
    // Double-null-terminated list.
    let mut from: Vec<u16> = Vec::new();
    for p in &allowed {
        from.extend(
            PathBuf::from(p)
                .as_os_str()
                .to_string_lossy()
                .encode_utf16(),
        );
        from.push(0);
    }
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: owner.unwrap_or_default(),
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION).0 as u16,
        ..Default::default()
    };
    // PROTECT-CHECKED: every path in `from` passed protect::check_all above.
    // SAFETY: `from` outlives the synchronous call.
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc == 0 {
        report.recycled = allowed;
    } else {
        report.error = Some(format!("recycle failed with error 0x{rc:X}"));
    }
    report
}

/// Empty the Recycle Bin on all drives without the system dialog or sound (DK-25). The caller
/// shows Mindoms's own confirmation first.
pub fn empty_recycle_bin() -> Result<(), String> {
    // PROTECT-CHECKED: empties the Recycle Bin itself; nothing outside it is deleted.
    // SAFETY: null root path = all drives.
    unsafe {
        SHEmptyRecycleBinW(
            None,
            windows::core::PCWSTR::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    }
    .map_err(|e| e.message())
}

/// Whether the Recycle Bin is empty (for the Dock icon and the disabled menu item).
pub fn recycle_bin_is_empty() -> bool {
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: valid struct with cbSize set.
    unsafe { SHQueryRecycleBinW(windows::core::PCWSTR::null(), &mut info) }
        .map(|_| info.i64NumItems == 0)
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    // DK-40f against the real system: known folders are protected, their children are not.
    #[test]
    fn real_known_folders() {
        let env = WinPathEnv;
        let downloads = known_folder(&FOLDERID_Downloads, KF_FLAG_DEFAULT).unwrap();
        std::fs::create_dir_all(&downloads).unwrap();
        assert_eq!(protect::check(&downloads, &env), Verdict::Protected);
        let lower = format!("{}\\", downloads.to_lowercase());
        assert_eq!(protect::check(&lower, &env), Verdict::Protected);
        let profile = known_folder(&FOLDERID_Profile, KF_FLAG_DEFAULT).unwrap();
        assert_eq!(protect::check(&profile, &env), Verdict::Protected);
        assert_eq!(protect::check("C:\\", &env), Verdict::Protected);
        let child = tempfile::Builder::new()
            .prefix("mindoms-test")
            .tempdir_in(&downloads)
            .unwrap();
        assert_eq!(
            protect::check(&child.path().to_string_lossy(), &env),
            Verdict::Allowed
        );
    }

    #[test]
    fn missing_path_is_unverifiable() {
        let v = protect::check(r"C:\definitely\not\here\mindoms", &WinPathEnv);
        assert!(matches!(v, Verdict::Unverifiable(_)));
    }
}

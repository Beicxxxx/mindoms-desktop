//! Recent documents for an app's Dock menu (DK-23 section 3), from the app's Jump List
//! through `IApplicationDocumentLists`. Tasks (section 4) have no public API and are not
//! read. The query runs on a worker thread; the menu waits at most 0.8 s, like media.

use std::sync::mpsc::channel;
use std::time::Duration;

use mindoms_core::apps::identity::AppId;
use windows::core::{GUID, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::{
    ApplicationDocumentLists, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, FOLDERID_System,
    FOLDERID_SystemX86, FOLDERID_UserProgramFiles, FOLDERID_Windows, IApplicationDocumentLists,
    IShellItem, SHGetKnownFolderPath, ADLT_RECENT, KF_FLAG_DEFAULT, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_NORMALDISPLAY,
};

const WAIT: Duration = Duration::from_millis(800);
/// DK-23: at most eight recent items.
pub const MAX: usize = 8;

/// One recent document: what the menu shows and what opening it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    pub name: String,
    pub path: String,
}

fn guid_text(g: &GUID) -> String {
    format!("{{{g:?}}}").to_uppercase()
}

/// The AppUserModelID Windows gives a desktop app that sets none: its path with the
/// longest matching known folder replaced by that folder's GUID, as in
/// `{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe`. `folders` holds
/// (folder path, GUID text) pairs; matching ignores case.
pub fn default_app_id(exe: &str, folders: &[(String, String)]) -> String {
    let lower = exe.to_lowercase();
    let best = folders
        .iter()
        .filter(|(dir, _)| {
            let d = dir.trim_end_matches('\\').to_lowercase();
            !d.is_empty() && lower.starts_with(&d) && lower[d.len()..].starts_with('\\')
        })
        .max_by_key(|(dir, _)| dir.trim_end_matches('\\').len());
    match best {
        Some((dir, guid)) => {
            let n = dir.trim_end_matches('\\').len();
            format!("{guid}{}", &exe[n..])
        }
        None => exe.to_owned(),
    }
}

fn known_folders() -> Vec<(String, String)> {
    [
        FOLDERID_ProgramFilesX64,
        FOLDERID_ProgramFilesX86,
        FOLDERID_System,
        FOLDERID_SystemX86,
        FOLDERID_Windows,
        FOLDERID_UserProgramFiles,
    ]
    .iter()
    .filter_map(|id| unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        Some((s?, guid_text(id)))
    })
    .collect()
}

fn app_id(app: &AppId, exe: Option<&str>) -> Option<String> {
    match app {
        AppId::FileManager => None,
        AppId::Aumid(a) => Some(a.clone()),
        AppId::Exe(e) => Some(default_app_id(exe.unwrap_or(e), &known_folders())),
    }
}

fn display(item: &IShellItem, kind: windows::Win32::UI::Shell::SIGDN) -> Option<String> {
    unsafe {
        let p = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn query(app: &AppId, exe: Option<&str>) -> Vec<Recent> {
    let Some(id) = app_id(app, exe) else {
        return Vec::new();
    };
    unsafe {
        let lists: IApplicationDocumentLists =
            match CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER) {
                Ok(l) => l,
                Err(e) => {
                    tracing::warn!("document lists unavailable: {e}");
                    return Vec::new();
                }
            };
        if lists.SetAppID(&HSTRING::from(id.as_str())).is_err() {
            return Vec::new();
        }
        let Ok(arr) = lists.GetList::<IObjectArray>(ADLT_RECENT, MAX as u32) else {
            return Vec::new();
        };
        let n = arr.GetCount().unwrap_or(0);
        (0..n)
            .filter_map(|i| arr.GetAt::<IShellItem>(i).ok())
            .filter_map(|item| {
                Some(Recent {
                    name: display(&item, SIGDN_NORMALDISPLAY)?,
                    path: display(&item, SIGDN_DESKTOPABSOLUTEPARSING)?,
                })
            })
            .take(MAX)
            .collect()
    }
}

/// Recent documents for an app, or none after 0.8 s.
pub fn recent(app: &AppId, exe: Option<&str>) -> Vec<Recent> {
    let (tx, rx) = channel();
    let app = app.clone();
    let exe = exe.map(str::to_owned);
    let spawned = std::thread::Builder::new()
        .name("recent-query".into())
        .spawn(move || unsafe {
            let ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let _ = tx.send(query(&app, exe.as_deref()));
            if ok {
                CoUninitialize();
            }
        });
    if spawned.is_err() {
        return Vec::new();
    }
    rx.recv_timeout(WAIT).unwrap_or_else(|_| {
        tracing::info!("recent items did not answer within 0.8 s");
        Vec::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ids() {
        let f = vec![
            (
                "C:\\Windows".to_string(),
                "{F38BF404-1D43-42F2-9305-67DE0B28FC23}".to_string(),
            ),
            (
                "C:\\Windows\\system32".to_string(),
                "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}".to_string(),
            ),
            (
                "C:\\Program Files".to_string(),
                "{6D809377-6AF0-444B-8957-A3773F02200E}".to_string(),
            ),
        ];
        assert_eq!(
            default_app_id("c:\\windows\\system32\\notepad.exe", &f),
            "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\notepad.exe"
        );
        assert_eq!(
            default_app_id("C:\\Program Files\\App\\a.exe", &f),
            "{6D809377-6AF0-444B-8957-A3773F02200E}\\App\\a.exe"
        );
        // A sibling folder that only shares a prefix does not match.
        assert_eq!(
            default_app_id("C:\\Program Files (x86)\\b.exe", &f),
            "C:\\Program Files (x86)\\b.exe"
        );
        assert_eq!(default_app_id("D:\\x.exe", &f), "D:\\x.exe");
    }
}

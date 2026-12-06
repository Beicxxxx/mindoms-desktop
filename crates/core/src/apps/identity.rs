//! Which app a window belongs to (APP-02).

use serde::{Deserialize, Serialize};

/// The identity of an app in the Dock and menu bar.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "kebab-case")]
pub enum AppId {
    /// Mindoms's file manager (Explorer in M1). Always first in the Dock.
    FileManager,
    /// An Application User Model ID, lower-cased.
    Aumid(String),
    /// Full executable path, lower-cased.
    Exe(String),
}

/// Facts the caller reads about a window to decide its app.
#[derive(Debug, Clone, Default)]
pub struct WindowAppFacts<'a> {
    /// The window belongs to the file manager process, or is an Explorer folder window
    /// (class `CabinetWClass`).
    pub is_file_manager: bool,
    /// AUMID from the window's property store (`System.AppUserModel.ID`).
    pub window_aumid: Option<&'a str>,
    /// AUMID from the process (packaged apps: `GetApplicationUserModelId`).
    pub process_aumid: Option<&'a str>,
    /// Full path of the process executable.
    pub exe_path: Option<&'a str>,
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// The app identity of a window, by APP-02's order.
pub fn app_id_for_window(f: &WindowAppFacts<'_>) -> Option<AppId> {
    if f.is_file_manager {
        return Some(AppId::FileManager);
    }
    if let Some(a) = non_empty(f.window_aumid).or(non_empty(f.process_aumid)) {
        return Some(AppId::Aumid(a.to_lowercase()));
    }
    non_empty(f.exe_path).map(|p| AppId::Exe(p.to_lowercase()))
}

/// A pinned app as far as merging is concerned.
#[derive(Debug, Clone)]
pub struct PinnedIdentity<'a> {
    pub id: &'a AppId,
    /// Lower-cased executable path, when known.
    pub exe: Option<&'a str>,
}

/// Merge rule (APP-02): a window whose executable equals a pinned app's executable joins that
/// pinned app — unless both sides have an AUMID and the AUMIDs differ (e.g. two web apps of the
/// same browser). Store apps never merge by executable.
///
/// Returns the index of the pinned app the window joins.
pub fn merge_with_pinned(
    window_id: &AppId,
    window_exe: Option<&str>,
    pinned: &[PinnedIdentity<'_>],
) -> Option<usize> {
    if let Some(i) = pinned.iter().position(|p| p.id == window_id) {
        return Some(i);
    }
    let exe = window_exe?.to_lowercase();
    if is_store_app_path(&exe) {
        return None;
    }
    pinned.iter().position(|p| {
        let same_exe = p.exe.is_some_and(|pe| pe.eq_ignore_ascii_case(&exe));
        let both_aumid_differ =
            matches!((p.id, window_id), (AppId::Aumid(a), AppId::Aumid(b)) if a != b);
        same_exe && !both_aumid_differ
    })
}

/// Whether a path is inside a packaged-app install folder.
pub fn is_store_app_path(path: &str) -> bool {
    path.to_lowercase().contains("\\windowsapps\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_of_sources() {
        let f = WindowAppFacts {
            is_file_manager: true,
            window_aumid: Some("X"),
            ..Default::default()
        };
        assert_eq!(app_id_for_window(&f), Some(AppId::FileManager));
        let f = WindowAppFacts {
            window_aumid: Some(" "),
            process_aumid: Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            exe_path: Some(r"C:\x.exe"),
            ..Default::default()
        };
        assert_eq!(
            app_id_for_window(&f),
            Some(AppId::Aumid(
                "microsoft.windowscalculator_8wekyb3d8bbwe!app".into()
            ))
        );
        let f = WindowAppFacts {
            exe_path: Some(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
            ..Default::default()
        };
        assert_eq!(
            app_id_for_window(&f),
            Some(AppId::Exe(
                r"c:\program files\mozilla firefox\firefox.exe".into()
            ))
        );
    }

    #[test]
    fn firefox_window_merges_with_pinned_firefox() {
        // Firefox sets its own AUMID on windows; the pin stores the exe path.
        let pin_id = AppId::Exe(r"c:\program files\mozilla firefox\firefox.exe".into());
        let pins = [PinnedIdentity {
            id: &pin_id,
            exe: Some(r"c:\program files\mozilla firefox\firefox.exe"),
        }];
        let win = AppId::Aumid("308046b0af4a39cb".into());
        assert_eq!(
            merge_with_pinned(
                &win,
                Some(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
                &pins
            ),
            Some(0)
        );
    }

    #[test]
    fn two_web_apps_do_not_merge() {
        let pin_id = AppId::Aumid("msedge._crx_aaa".into());
        let pins = [PinnedIdentity {
            id: &pin_id,
            exe: Some(r"c:\edge\msedge.exe"),
        }];
        let win = AppId::Aumid("msedge._crx_bbb".into());
        assert_eq!(
            merge_with_pinned(&win, Some(r"c:\edge\msedge.exe"), &pins),
            None
        );
    }

    #[test]
    fn store_apps_do_not_merge_by_exe() {
        let pin_id = AppId::Exe(r"c:\program files\windowsapps\a_1_x64__p\a.exe".into());
        let pins = [PinnedIdentity {
            id: &pin_id,
            exe: Some(r"c:\program files\windowsapps\a_1_x64__p\a.exe"),
        }];
        let win = AppId::Aumid("a_p!app".into());
        assert_eq!(
            merge_with_pinned(
                &win,
                Some(r"C:\Program Files\WindowsApps\a_1_x64__p\a.exe"),
                &pins
            ),
            None
        );
    }
}

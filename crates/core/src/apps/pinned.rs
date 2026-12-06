//! The pinned app list and its file (APP-20).

use serde::{Deserialize, Serialize};
use std::path::Path;

use super::identity::AppId;
use crate::atomic_file;

pub const FILE_NAME: &str = "pinned.toml";

/// One pinned app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedApp {
    pub id: AppId,
    /// What to start: a shortcut, an executable, a URL or `shell:AppsFolder\<AUMID>`.
    pub target: String,
    pub name: String,
    /// Lower-cased executable path, when known (used by APP-02 merging and APP-21).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
}

/// A pinned folder shown after the separator (DK-43).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedFolder {
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PinnedList {
    /// Set once the first-run import from the Windows taskbar has happened (APP-04).
    #[serde(default)]
    pub imported: bool,
    #[serde(default)]
    pub apps: Vec<PinnedApp>,
    #[serde(default)]
    pub folders: Vec<PinnedFolder>,
}

impl PinnedList {
    /// Load; a missing or damaged file gives an empty list plus an error message for the log.
    pub fn load(path: &Path) -> (PinnedList, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str::<PinnedList>(&text) {
                Ok(mut l) => {
                    l.apps.retain(|a| a.id != AppId::FileManager);
                    (l, None)
                }
                Err(e) => (
                    PinnedList::default(),
                    Some(format!("pinned list is damaged: {e}")),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (PinnedList::default(), None),
            Err(e) => (
                PinnedList::default(),
                Some(format!("cannot read pinned list: {e}")),
            ),
        }
    }

    /// Save atomically (write temp file, then replace).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).expect("pinned list always serializes");
        atomic_file::write(path, text.as_bytes())
    }

    pub fn position(&self, id: &AppId) -> Option<usize> {
        self.apps.iter().position(|a| &a.id == id)
    }

    /// Pin `app` before index `at` (clamped). An app already pinned is only moved (DK-42).
    pub fn pin_at(&mut self, app: PinnedApp, at: usize) {
        let mut at = at;
        if let Some(old) = self.position(&app.id) {
            self.apps.remove(old);
            if old < at {
                at -= 1;
            }
        }
        let at = at.min(self.apps.len());
        self.apps.insert(at, app);
    }

    pub fn unpin(&mut self, id: &AppId) -> Option<PinnedApp> {
        self.position(id).map(|i| self.apps.remove(i))
    }

    /// Move a pinned app to index `to` (DK-30).
    pub fn move_to(&mut self, id: &AppId, to: usize) -> bool {
        let Some(from) = self.position(id) else {
            return false;
        };
        let app = self.apps.remove(from);
        let to = to.min(self.apps.len());
        self.apps.insert(to, app);
        true
    }
}

/// One pin read from the Windows taskbar (APP-04).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskbandPin {
    /// A shortcut file in the taskbar's pinned-shortcut folder, by file name.
    Shortcut(String),
    /// A packaged app pinned without a shortcut file, by AUMID.
    Aumid(String),
}

/// UTF-16LE runs of printable characters, at least `min` long, found anywhere in `blob`
/// (at either byte alignment).
fn utf16_strings(blob: &[u8], min: usize) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for align in 0..2 {
        let mut cur = String::new();
        let mut start = align;
        let mut i = align;
        while i + 1 < blob.len() {
            let u = u16::from_le_bytes([blob[i], blob[i + 1]]);
            match char::from_u32(u as u32) {
                Some(c) if !c.is_control() && u != 0 => {
                    if cur.is_empty() {
                        start = i;
                    }
                    cur.push(c);
                }
                _ => {
                    if cur.chars().count() >= min {
                        out.push((start, std::mem::take(&mut cur)));
                    }
                    cur.clear();
                }
            }
            i += 2;
        }
        if cur.chars().count() >= min {
            out.push((start, cur));
        }
    }
    out.sort_by_key(|(p, _)| *p);
    out
}

fn looks_like_aumid(s: &str) -> bool {
    // `PackageFamilyName!AppId`: family name is `Name_PublisherId` (13 lower-case chars).
    let Some((family, app)) = s.split_once('!') else {
        return false;
    };
    let Some((_, publisher)) = family.rsplit_once('_') else {
        return false;
    };
    publisher.len() == 13
        && publisher.chars().all(|c| c.is_ascii_alphanumeric())
        && !app.is_empty()
        && !s.contains([' ', '\\', '/'])
}

/// Order of the taskbar's pins (APP-04). `blob` is the `Favorites` value of
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband`, which holds the pins
/// in taskbar order; `shortcuts` are the file names in the pinned-shortcut folder. The blob's
/// layout is not documented, so it is only searched for the shortcut names and for AUMIDs;
/// shortcuts not found in it follow in name order.
pub fn taskband_order(blob: &[u8], shortcuts: &[String]) -> Vec<TaskbandPin> {
    let mut out: Vec<TaskbandPin> = Vec::new();
    let mut seen_lnk: Vec<String> = Vec::new();
    for (_, s) in utf16_strings(blob, 5) {
        let lower = s.to_lowercase();
        if let Some(name) = shortcuts
            .iter()
            .find(|n| lower.ends_with(&n.to_lowercase()) && !seen_lnk.contains(n))
        {
            seen_lnk.push(name.clone());
            out.push(TaskbandPin::Shortcut(name.clone()));
            continue;
        }
        // An AUMID may follow other bytes in the same run: keep the trailing run of
        // characters an AUMID can contain.
        let tail = s
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '!'))
            .last()
            .map_or(s.len(), |(i, _)| i);
        let candidate = &s[tail..];
        if looks_like_aumid(candidate) {
            let pin = TaskbandPin::Aumid(candidate.to_owned());
            if !out.contains(&pin) {
                out.push(pin);
            }
        }
    }
    let mut rest: Vec<&String> = shortcuts.iter().filter(|n| !seen_lnk.contains(n)).collect();
    rest.sort_by_key(|n| n.to_lowercase());
    out.extend(rest.into_iter().map(|n| TaskbandPin::Shortcut(n.clone())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(n: &str) -> PinnedApp {
        PinnedApp {
            id: AppId::Exe(format!("c:\\{n}.exe")),
            target: format!("C:\\{n}.exe"),
            name: n.into(),
            exe: Some(format!("c:\\{n}.exe")),
        }
    }

    #[test]
    fn save_and_load_keep_order() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(FILE_NAME);
        let mut l = PinnedList::default();
        l.pin_at(app("a"), 9);
        l.pin_at(app("b"), 9);
        l.pin_at(app("c"), 9);
        assert!(l.move_to(&app("c").id, 0));
        l.save(&p).unwrap();
        let (back, err) = PinnedList::load(&p);
        assert!(err.is_none());
        let names: Vec<_> = back.apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["c", "a", "b"]);
    }

    #[test]
    fn pinning_existing_moves_it() {
        let mut l = PinnedList::default();
        for n in ["a", "b", "c"] {
            l.pin_at(app(n), 99);
        }
        l.pin_at(app("a"), 3); // before index 3 = after c
        let names: Vec<_> = l.apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["b", "c", "a"]);
    }

    #[test]
    fn damaged_file_is_reported() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(FILE_NAME);
        std::fs::write(&p, "apps = 3").unwrap();
        let (l, err) = PinnedList::load(&p);
        assert!(l.apps.is_empty());
        assert!(err.is_some());
    }

    #[test]
    fn missing_file_is_empty_without_error() {
        let d = tempfile::tempdir().unwrap();
        let (l, err) = PinnedList::load(&d.path().join("none.toml"));
        assert_eq!(l, PinnedList::default());
        assert!(err.is_none());
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
    }

    // APP-04a: order follows the blob; AUMIDs without shortcut files are found too.
    #[test]
    fn taskband_order_follows_blob() {
        let mut blob = vec![1, 2, 3];
        blob.extend(utf16("Microsoft Edge.lnk"));
        blob.extend([0, 0, 7]);
        blob.extend(utf16("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"));
        blob.extend([0, 0]);
        let shortcuts = vec!["Zoom.lnk".to_string(), "Microsoft Edge.lnk".to_string()];
        assert_eq!(
            taskband_order(&blob, &shortcuts),
            vec![
                TaskbandPin::Shortcut("Microsoft Edge.lnk".into()),
                TaskbandPin::Aumid("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".into()),
                TaskbandPin::Shortcut("Zoom.lnk".into()),
            ]
        );
        assert!(!looks_like_aumid("hello!world"));
    }
}

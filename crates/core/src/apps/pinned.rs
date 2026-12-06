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
}

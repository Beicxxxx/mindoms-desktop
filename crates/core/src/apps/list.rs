//! The ordered app list shown in the Dock (APP-03, DK-10).

use std::collections::HashMap;

use super::identity::AppId;
use super::WinId;

/// How long an app started from the Dock keeps its icon before its first window appears.
pub const LAUNCH_GRACE_MS: u64 = 20_000;

/// One running app group as reported by the window scan, in first-seen order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub id: AppId,
    pub name: String,
    pub exe: Option<String>,
    /// App windows, most recently active first.
    pub windows: Vec<WinId>,
}

/// One entry of the app part of the Dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    pub id: AppId,
    pub name: String,
    pub pinned: bool,
    pub windows: Vec<WinId>,
    /// Started from the Dock and still waiting for a window.
    pub launching: bool,
}

impl AppEntry {
    pub fn is_running(&self) -> bool {
        !self.windows.is_empty() || self.id == AppId::FileManager
    }
}

/// Keeps first-seen order for running unpinned apps and the launch grace period.
#[derive(Debug, Default)]
pub struct AppList {
    seen_order: Vec<AppId>,
    launches: HashMap<AppId, u64>,
}

impl AppList {
    /// Record that the user started `id` from the Dock at `now_ms`.
    pub fn note_launch(&mut self, id: AppId, now_ms: u64) {
        self.launches.insert(id, now_ms);
    }

    /// Build the ordered list: file manager, pinned (user order), running unpinned (first-seen
    /// order). Unpinned apps without windows disappear at once, except during the launch grace.
    pub fn build(
        &mut self,
        pinned: &[(AppId, String)],
        running: &[RunningApp],
        now_ms: u64,
    ) -> Vec<AppEntry> {
        // Forget expired launches and launches that produced a window.
        self.launches.retain(|id, t| {
            now_ms.saturating_sub(*t) < LAUNCH_GRACE_MS
                && !running.iter().any(|r| &r.id == id && !r.windows.is_empty())
        });

        let by_id: HashMap<&AppId, &RunningApp> = running.iter().map(|r| (&r.id, r)).collect();
        let mut out = Vec::new();

        let fm = by_id.get(&AppId::FileManager);
        out.push(AppEntry {
            id: AppId::FileManager,
            name: fm.map(|r| r.name.clone()).unwrap_or_default(),
            pinned: true,
            windows: fm.map(|r| r.windows.clone()).unwrap_or_default(),
            launching: false,
        });

        for (id, name) in pinned.iter().filter(|(id, _)| *id != AppId::FileManager) {
            let r = by_id.get(id);
            out.push(AppEntry {
                id: id.clone(),
                name: r.map(|r| r.name.clone()).unwrap_or_else(|| name.clone()),
                pinned: true,
                windows: r.map(|r| r.windows.clone()).unwrap_or_default(),
                launching: self.launches.contains_key(id),
            });
        }

        // Update first-seen order.
        for r in running {
            if !r.windows.is_empty() && !self.seen_order.contains(&r.id) {
                self.seen_order.push(r.id.clone());
            }
        }
        for id in self.launches.keys() {
            if !self.seen_order.contains(id) {
                self.seen_order.push(id.clone());
            }
        }
        let is_pinned =
            |id: &AppId| *id == AppId::FileManager || pinned.iter().any(|(p, _)| p == id);
        let launches = &self.launches;
        self.seen_order.retain(|id| {
            by_id.get(id).is_some_and(|r| !r.windows.is_empty()) || launches.contains_key(id)
        });
        for id in &self.seen_order {
            if is_pinned(id) {
                continue;
            }
            let r = by_id.get(id);
            out.push(AppEntry {
                id: id.clone(),
                name: r.map(|r| r.name.clone()).unwrap_or_default(),
                pinned: false,
                windows: r.map(|r| r.windows.clone()).unwrap_or_default(),
                launching: self.launches.contains_key(id),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe(n: &str) -> AppId {
        AppId::Exe(n.into())
    }

    fn run(n: &str, w: &[WinId]) -> RunningApp {
        RunningApp {
            id: exe(n),
            name: n.into(),
            exe: None,
            windows: w.to_vec(),
        }
    }

    fn ids(v: &[AppEntry]) -> Vec<String> {
        v.iter()
            .map(|e| match &e.id {
                AppId::FileManager => "fm".into(),
                AppId::Exe(s) | AppId::Aumid(s) => s.clone(),
            })
            .collect()
    }

    #[test]
    fn order_is_fm_pinned_then_first_seen() {
        let mut l = AppList::default();
        let pinned = vec![
            (exe("edge"), "Edge".into()),
            (exe("notepad"), "Notepad".into()),
        ];
        let v = l.build(&pinned, &[run("b", &[1]), run("notepad", &[2])], 0);
        assert_eq!(ids(&v), ["fm", "edge", "notepad", "b"]);
        let v = l.build(&pinned, &[run("a", &[3]), run("b", &[1])], 10);
        assert_eq!(ids(&v), ["fm", "edge", "notepad", "b", "a"]);
        assert!(v[2].windows.is_empty());
    }

    // APP-03a: closing the last window removes an unpinned app.
    #[test]
    fn closed_unpinned_app_disappears() {
        let mut l = AppList::default();
        l.build(&[], &[run("x", &[1])], 0);
        let v = l.build(&[], &[], 500);
        assert_eq!(ids(&v), ["fm"]);
    }

    // APP-03b: a slow launch keeps its icon up to 20 s.
    #[test]
    fn launch_grace_keeps_icon() {
        let mut l = AppList::default();
        l.note_launch(exe("slow"), 0);
        let v = l.build(&[], &[], 5_000);
        assert_eq!(ids(&v), ["fm", "slow"]);
        assert!(v[1].launching);
        let v = l.build(&[], &[], 20_000);
        assert_eq!(ids(&v), ["fm"]);
    }

    #[test]
    fn launch_ends_when_window_appears() {
        let mut l = AppList::default();
        l.note_launch(exe("x"), 0);
        let v = l.build(&[], &[run("x", &[7])], 1_000);
        assert!(!v[1].launching);
    }
}

//! Activating and hiding apps (APP-30, APP-31).

use std::collections::HashMap;

use super::WinId;

/// State of one app window, as the caller reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinState {
    pub id: WinId,
    pub minimized: bool,
    /// Position in the global z-order; 0 is the topmost window.
    pub z: u32,
    /// Higher = used more recently.
    pub last_active: u64,
}

/// What activating an app should do (APP-30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Activation {
    /// No windows: start the app (and start the launch bounce).
    Launch,
    /// Restore the hidden windows, keeping their order (back to front), then make the last one
    /// foreground.
    RestoreHidden(Vec<WinId>),
    /// All windows minimized: restore the most recently used one and make it foreground.
    RestoreMostRecent(WinId),
    /// Raise every non-minimized window, keeping their relative order (back to front), then
    /// make the topmost foreground.
    RaiseAll(Vec<WinId>),
}

/// Decide how to activate an app whose windows are `wins`. `hidden` holds windows marked hidden.
pub fn plan_activation(wins: &[WinState], hidden: &HiddenMarks) -> Activation {
    if wins.is_empty() {
        return Activation::Launch;
    }
    let mut hidden_wins: Vec<&WinState> = wins.iter().filter(|w| hidden.is_hidden(w.id)).collect();
    if !hidden_wins.is_empty() {
        // Back to front: highest z first.
        hidden_wins.sort_by_key(|w| std::cmp::Reverse(w.z));
        return Activation::RestoreHidden(hidden_wins.iter().map(|w| w.id).collect());
    }
    let mut visible: Vec<&WinState> = wins.iter().filter(|w| !w.minimized).collect();
    if visible.is_empty() {
        let w = wins
            .iter()
            .max_by_key(|w| w.last_active)
            .expect("non-empty");
        return Activation::RestoreMostRecent(w.id);
    }
    visible.sort_by_key(|w| std::cmp::Reverse(w.z));
    Activation::RaiseAll(visible.iter().map(|w| w.id).collect())
}

/// Grace period after hiding during which a window is not checked for "restored" (APP-31).
pub const HIDE_GRACE_MS: u64 = 1_500;

/// Windows marked "hidden" by Mindoms (APP-31).
#[derive(Debug, Default, Clone)]
pub struct HiddenMarks {
    marks: HashMap<WinId, u64>,
}

impl HiddenMarks {
    pub fn mark(&mut self, id: WinId, now_ms: u64) {
        self.marks.insert(id, now_ms);
    }

    pub fn is_hidden(&self, id: WinId) -> bool {
        self.marks.contains_key(&id)
    }

    pub fn clear(&mut self, id: WinId) {
        self.marks.remove(&id);
    }

    pub fn clear_all(&mut self) -> Vec<WinId> {
        self.marks.drain().map(|(k, _)| k).collect()
    }

    /// Drop marks of windows that the user restored some other way (Alt+Tab …) or that are
    /// gone. `is_minimized` returns `None` for a window that no longer exists.
    pub fn refresh(&mut self, now_ms: u64, is_minimized: impl Fn(WinId) -> Option<bool>) {
        self.marks.retain(|&id, &mut t| match is_minimized(id) {
            None => false,
            Some(_) if now_ms.saturating_sub(t) < HIDE_GRACE_MS => true,
            Some(min) => min,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: WinId, minimized: bool, z: u32, last: u64) -> WinState {
        WinState {
            id,
            minimized,
            z,
            last_active: last,
        }
    }

    #[test]
    fn no_windows_launches() {
        assert_eq!(
            plan_activation(&[], &HiddenMarks::default()),
            Activation::Launch
        );
    }

    // APP-30a: all three come forward in their order.
    #[test]
    fn raises_all_in_order() {
        let wins = [w(1, false, 5, 1), w(2, false, 3, 2), w(3, false, 9, 3)];
        assert_eq!(
            plan_activation(&wins, &HiddenMarks::default()),
            Activation::RaiseAll(vec![3, 1, 2])
        );
    }

    // APP-30b.
    #[test]
    fn all_minimized_restores_most_recent() {
        let wins = [w(1, true, 5, 10), w(2, true, 3, 20), w(3, true, 9, 15)];
        assert_eq!(
            plan_activation(&wins, &HiddenMarks::default()),
            Activation::RestoreMostRecent(2)
        );
    }

    #[test]
    fn hidden_windows_come_back_first() {
        let mut h = HiddenMarks::default();
        h.mark(1, 0);
        h.mark(2, 0);
        let wins = [w(1, true, 2, 0), w(2, true, 7, 0), w(3, false, 1, 0)];
        assert_eq!(
            plan_activation(&wins, &h),
            Activation::RestoreHidden(vec![2, 1])
        );
    }

    // APP-31c: a window restored via Alt+Tab loses its mark (after the grace period).
    #[test]
    fn marks_clear_when_restored_elsewhere() {
        let mut h = HiddenMarks::default();
        h.mark(1, 0);
        h.mark(2, 0);
        h.refresh(1_000, |_| Some(false)); // still animating: kept
        assert!(h.is_hidden(1));
        h.refresh(2_000, |id| if id == 1 { Some(false) } else { Some(true) });
        assert!(!h.is_hidden(1));
        assert!(h.is_hidden(2));
        h.refresh(3_000, |_| None);
        assert!(!h.is_hidden(2));
    }
}

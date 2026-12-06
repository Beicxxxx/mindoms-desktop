//! Taskbar settings Mindoms changes while running, and the recovery record that lets them be
//! restored even after a crash (TBW-02, SUP-32).

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::atomic_file;
use crate::geometry::Rect;

/// File name of the recovery state inside the Mindoms data folder.
pub const STATE_FILE: &str = "state.toml";

/// The original value of "Show my taskbar on all displays" (`MMTaskbarEnabled`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "kebab-case")]
pub enum Original {
    /// The registry value did not exist.
    Missing,
    Value(u32),
}

/// What to do at start-up with the multi-monitor taskbar setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartPlan {
    /// Save this as the original (only when no record exists yet).
    pub record: Option<Original>,
    /// Write 0 and notify Explorer.
    pub write_off: bool,
}

/// TBW-02 steps 1–3. `current` is the value read now; `existing` the record left by a previous
/// run (present after a crash: it must not be overwritten).
pub fn plan_start(current: Option<u32>, existing: Option<Original>) -> StartPlan {
    if current == Some(0) {
        return StartPlan {
            record: None,
            write_off: false,
        };
    }
    StartPlan {
        record: if existing.is_none() {
            Some(current.map_or(Original::Missing, Original::Value))
        } else {
            None
        },
        write_off: true,
    }
}

/// TBW-02 step 4: what to write back at exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreAction {
    Nothing,
    Delete,
    Write(u32),
}

pub fn plan_restore(record: Option<Original>) -> RestoreAction {
    match record {
        None => RestoreAction::Nothing,
        Some(Original::Missing) => RestoreAction::Delete,
        Some(Original::Value(v)) => RestoreAction::Write(v),
    }
}

/// Everything Mindoms must be able to undo, persisted while it runs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RecoveryState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mm_taskbar: Option<Original>,
    /// Primary monitor work area before Mindoms changed it (SUP-02 step 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_work_area: Option<Rect>,
    /// Set while Mindoms runs; still set at next start means the last run did not exit cleanly.
    #[serde(default)]
    pub running: bool,
    /// Set by the watchdog when it gave up restarting a component (SUP-23); the next start
    /// points the user at the log, then clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_failure: Option<String>,
}

impl RecoveryState {
    pub fn load(path: &Path) -> RecoveryState {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        atomic_file::write(
            path,
            toml::to_string_pretty(self).expect("serializes").as_bytes(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn already_off_does_nothing() {
        assert_eq!(
            plan_start(Some(0), None),
            StartPlan {
                record: None,
                write_off: false
            }
        );
    }

    // TBW-02a.
    #[test]
    fn records_then_restores() {
        let p = plan_start(Some(1), None);
        assert_eq!(p.record, Some(Original::Value(1)));
        assert!(p.write_off);
        assert_eq!(plan_restore(p.record), RestoreAction::Write(1));
        let p = plan_start(None, None);
        assert_eq!(p.record, Some(Original::Missing));
        assert_eq!(plan_restore(p.record), RestoreAction::Delete);
    }

    // TBW-02b: crash, restart, exit → still "on".
    #[test]
    fn crash_keeps_first_record() {
        let first = plan_start(Some(1), None).record;
        // Crash: value is now 0 in the registry, record still Value(1).
        let second = plan_start(Some(0), first);
        assert!(!second.write_off);
        assert_eq!(plan_restore(first), RestoreAction::Write(1));
        // Explorer turned it back on meanwhile: still keep the first record.
        let third = plan_start(Some(1), first);
        assert_eq!(third.record, None);
        assert!(third.write_off);
    }

    #[test]
    fn state_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(STATE_FILE);
        let s = RecoveryState {
            mm_taskbar: Some(Original::Value(1)),
            primary_work_area: Some(Rect::new(0, 0, 1920, 1032)),
            running: true,
            last_failure: Some("dock".into()),
        };
        s.save(&p).unwrap();
        assert_eq!(RecoveryState::load(&p), s);
        assert_eq!(
            RecoveryState::load(&d.path().join("none")),
            RecoveryState::default()
        );
    }
}

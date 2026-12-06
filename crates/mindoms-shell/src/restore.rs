//! Undoing Mindoms' changes to Windows (SUP-32, SUP-33, SUP-34).
//!
//! Everything here reads the recovery record from disk instead of in-memory state, so the same
//! code serves a normal exit, a crash handler and the watchdog cleaning up after a killed
//! supervisor.

use std::sync::atomic::{AtomicBool, Ordering};

use mindoms_common::paths;
use mindoms_core::taskbar::{plan_restore, RecoveryState, RestoreAction};

use crate::system;

static DONE: AtomicBool = AtomicBool::new(false);

/// How the restore was triggered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Normal exit or crash of the supervisor itself.
    Exit,
    /// Shell restart (SUP-30): the new supervisor takes over at once; keep the recovery record's
    /// originals for it.
    Restart,
    /// The watchdog cleaning up after a dead or hung supervisor: also start Explorer if needed
    /// and reload cursors (SUP-34).
    Recover,
    /// Windows session ending: restore, never start Explorer.
    SessionEnd,
}

/// Restore Windows taskbars, the multi-monitor setting and work areas. Runs once per process;
/// later calls return at once.
pub fn restore(mode: Mode) {
    if DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    let state_path = paths::state_file();
    let mut state = RecoveryState::load(&state_path);

    if mode == Mode::Recover {
        system::ensure_explorer();
        system::reload_cursors();
    }

    // Step 2: show every taskbar, enumerated afresh.
    system::show_taskbars();

    // Step 3: multi-monitor taskbar setting (TBW-02 step 4). On restart the new supervisor
    // keeps the setting off, so leave both registry and record as they are.
    if mode != Mode::Restart {
        match plan_restore(state.mm_taskbar) {
            RestoreAction::Nothing => {}
            RestoreAction::Delete => {
                system::write_mm_taskbar(None);
            }
            RestoreAction::Write(v) => {
                system::write_mm_taskbar(Some(v));
            }
        }
        if state.mm_taskbar.is_some() {
            let _ = system::notify_tray_settings().join();
            state.mm_taskbar = None;
        }
    }

    // Step 4: secondary monitors get the whole monitor; the primary its recorded area.
    let mons = system::monitors();
    let mut last = None;
    for m in mons.iter().filter(|m| !m.primary) {
        if m.work != m.rect {
            system::set_work_area(m.rect, false);
            last = Some(m.rect);
        }
    }
    if let Some(primary) = mons.iter().find(|m| m.primary) {
        let target = state
            .primary_work_area
            .filter(|r| primary.rect.covers(r) && !r.is_empty())
            .unwrap_or(primary.rect);
        system::set_work_area(target, true);
    } else if let Some(r) = last {
        system::set_work_area(r, true);
    }

    if mode != Mode::Restart {
        state.primary_work_area = None;
    }
    state.running = false;
    if let Err(e) = state.save(&state_path) {
        tracing::error!("cannot save {}: {e}", state_path.display());
    }
    tracing::info!("restore complete ({mode:?})");
}

/// Crash-handler entry (`mindoms_common::crash::install`).
pub fn on_crash() {
    restore(Mode::Exit);
}

/// End this process at once, skipping runtime teardown (SUP-32 edge case: a background thread
/// still logging during teardown can crash, and Windows Error Reporting then holds the process
/// and its single-instance lock).
pub fn exit_now(code: u32) -> ! {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: terminating our own process.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), code);
    }
    std::process::exit(code as i32)
}

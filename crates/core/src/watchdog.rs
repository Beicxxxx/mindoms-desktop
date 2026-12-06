//! Watchdog decisions (SUP-21, SUP-22, SUP-23).
//!
//! The watchdog process samples each component once a second: the heartbeat counter the
//! component's main loop increments, and whether an empty message to its main window answered
//! within one second. This module turns those samples into actions.

use std::collections::VecDeque;

/// Heartbeat unchanged this long → hung (SUP-21).
pub const HEARTBEAT_TIMEOUT_MS: u64 = 10_000;
/// Message pings failing this long → hung (SUP-21).
pub const PING_TIMEOUT_MS: u64 = 5_000;
/// A gap between checks longer than this means the PC slept; timers reset (SUP-21).
pub const SLEEP_GAP_MS: u64 = 5_000;
/// Not ready after this long → start failed (SUP-22).
pub const STARTUP_TIMEOUT_MS: u64 = 60_000;
/// Restart-loop guard: this many restarts within the window stops restarting (SUP-23).
pub const MAX_RESTARTS: usize = 3;
pub const RESTART_WINDOW_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HangReason {
    HeartbeatStopped,
    NotResponding,
    StartupTimeout,
}

impl HangReason {
    /// Text for the log (SUP-21b asks for "heartbeat stopped").
    pub fn describe(&self) -> &'static str {
        match self {
            HangReason::HeartbeatStopped => "heartbeat stopped",
            HangReason::NotResponding => "main window not responding",
            HangReason::StartupTimeout => "not ready within 60 s of starting",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    /// Kill, wait up to 5 s, wait 0.5 s, start again.
    Restart(HangReason),
    /// Too many restarts: stop and run the SUP-34 recovery.
    GiveUp(HangReason),
}

/// One sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub now_ms: u64,
    pub heartbeat: u64,
    /// `None` when no main window is known yet.
    pub ping_ok: Option<bool>,
    pub ready: bool,
}

/// Per-component watchdog state.
#[derive(Debug, Clone)]
pub struct ComponentWatch {
    started_ms: u64,
    last_check_ms: u64,
    last_beat: u64,
    last_beat_change_ms: u64,
    ping_failing_since: Option<u64>,
    restarts: VecDeque<u64>,
}

impl ComponentWatch {
    pub fn new(now_ms: u64) -> Self {
        Self {
            started_ms: now_ms,
            last_check_ms: now_ms,
            last_beat: 0,
            last_beat_change_ms: now_ms,
            ping_failing_since: None,
            restarts: VecDeque::new(),
        }
    }

    fn reset_timers(&mut self, now_ms: u64) {
        self.last_beat_change_ms = now_ms;
        self.ping_failing_since = None;
    }

    /// The component was (re)started at `now_ms`.
    pub fn on_started(&mut self, now_ms: u64) {
        self.started_ms = now_ms;
        self.last_check_ms = now_ms;
        self.reset_timers(now_ms);
    }

    /// Feed one sample and get the action.
    pub fn check(&mut self, s: Sample) -> Action {
        let gap = s.now_ms.saturating_sub(self.last_check_ms);
        self.last_check_ms = s.now_ms;
        if gap > SLEEP_GAP_MS {
            // Woke from sleep or hibernation: this round never counts as hung.
            self.started_ms = self.started_ms.saturating_add(gap);
            self.reset_timers(s.now_ms);
            self.last_beat = s.heartbeat;
            return Action::None;
        }

        if !s.ready {
            if s.now_ms.saturating_sub(self.started_ms) > STARTUP_TIMEOUT_MS {
                return self.restart(HangReason::StartupTimeout, s.now_ms);
            }
            self.last_beat = s.heartbeat;
            self.reset_timers(s.now_ms);
            return Action::None;
        }

        if s.heartbeat != self.last_beat {
            self.last_beat = s.heartbeat;
            self.last_beat_change_ms = s.now_ms;
        }
        match s.ping_ok {
            Some(false) => {
                let since = *self.ping_failing_since.get_or_insert(s.now_ms);
                if s.now_ms.saturating_sub(since) >= PING_TIMEOUT_MS {
                    return self.restart(HangReason::NotResponding, s.now_ms);
                }
            }
            _ => self.ping_failing_since = None,
        }
        if s.now_ms.saturating_sub(self.last_beat_change_ms) >= HEARTBEAT_TIMEOUT_MS {
            return self.restart(HangReason::HeartbeatStopped, s.now_ms);
        }
        Action::None
    }

    /// The component exited on its own (crash). Returns whether to restart it.
    pub fn on_exited(&mut self, now_ms: u64) -> Action {
        self.restart(HangReason::NotResponding, now_ms)
    }

    fn restart(&mut self, reason: HangReason, now_ms: u64) -> Action {
        while self
            .restarts
            .front()
            .is_some_and(|&t| now_ms.saturating_sub(t) > RESTART_WINDOW_MS)
        {
            self.restarts.pop_front();
        }
        if self.restarts.len() >= MAX_RESTARTS {
            return Action::GiveUp(reason);
        }
        self.restarts.push_back(now_ms);
        self.on_started(now_ms);
        Action::Restart(reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(
        w: &mut ComponentWatch,
        from: u64,
        to: u64,
        beat: impl Fn(u64) -> u64,
        ping: Option<bool>,
    ) -> Vec<(u64, Action)> {
        let mut out = Vec::new();
        let mut t = from;
        while t <= to {
            let a = w.check(Sample {
                now_ms: t,
                heartbeat: beat(t),
                ping_ok: ping,
                ready: true,
            });
            if a != Action::None {
                out.push((t, a));
            }
            t += 1000;
        }
        out
    }

    // SUP-21a: steady heartbeat, never restarted (30 minutes).
    #[test]
    fn healthy_component_is_left_alone() {
        let mut w = ComponentWatch::new(0);
        let r = run(&mut w, 1000, 30 * 60 * 1000, |t| t / 1000, Some(true));
        assert!(r.is_empty());
    }

    // SUP-21b: paused UI thread for 12 s → restart between 10 and 12 s, "heartbeat stopped".
    #[test]
    fn frozen_heartbeat_restarts() {
        let mut w = ComponentWatch::new(0);
        run(&mut w, 1000, 5000, |t| t, Some(true));
        let r = run(&mut w, 6000, 18000, |_| 5000, Some(true));
        assert_eq!(r.len(), 1);
        let (t, a) = r[0];
        assert!((15_000..=17_000).contains(&t), "{t}");
        assert_eq!(a, Action::Restart(HangReason::HeartbeatStopped));
    }

    #[test]
    fn failing_pings_restart_after_five_seconds() {
        let mut w = ComponentWatch::new(0);
        let r = run(&mut w, 1000, 8000, |t| t, Some(false));
        assert_eq!(r[0], (6000, Action::Restart(HangReason::NotResponding)));
    }

    // SUP-21c: sleep for a minute.
    #[test]
    fn sleep_gap_is_ignored() {
        let mut w = ComponentWatch::new(0);
        run(&mut w, 1000, 3000, |t| t, Some(true));
        let a = w.check(Sample {
            now_ms: 63_000,
            heartbeat: 3000,
            ping_ok: Some(true),
            ready: true,
        });
        assert_eq!(a, Action::None);
        let r = run(&mut w, 64_000, 70_000, |t| t, Some(true));
        assert!(r.is_empty());
    }

    // SUP-22a: a slow start is not a hang.
    #[test]
    fn startup_grace() {
        let mut w = ComponentWatch::new(0);
        for t in (1000..=15_000).step_by(1000) {
            let a = w.check(Sample {
                now_ms: t,
                heartbeat: 0,
                ping_ok: None,
                ready: false,
            });
            assert_eq!(a, Action::None);
        }
        let r = run(&mut w, 16_000, 30_000, |t| t, Some(true));
        assert!(r.is_empty());
        let mut w = ComponentWatch::new(0);
        let mut got = None;
        for t in (1000..=62_000).step_by(1000) {
            let a = w.check(Sample {
                now_ms: t,
                heartbeat: 0,
                ping_ok: None,
                ready: false,
            });
            if a != Action::None {
                got = Some(a);
                break;
            }
        }
        assert_eq!(got, Some(Action::Restart(HangReason::StartupTimeout)));
    }

    // SUP-23a.
    #[test]
    fn restart_loop_gives_up() {
        let mut w = ComponentWatch::new(0);
        assert!(matches!(w.on_exited(1000), Action::Restart(_)));
        assert!(matches!(w.on_exited(2000), Action::Restart(_)));
        assert!(matches!(w.on_exited(3000), Action::Restart(_)));
        assert!(matches!(w.on_exited(4000), Action::GiveUp(_)));
        // After the window passes, restarting is allowed again.
        let mut w = ComponentWatch::new(0);
        w.on_exited(0);
        w.on_exited(1000);
        w.on_exited(2000);
        assert!(matches!(w.on_exited(70_000), Action::Restart(_)));
    }
}

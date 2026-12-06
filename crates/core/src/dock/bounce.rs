//! Icon bounce (DK-14).

use std::collections::HashMap;

use crate::apps::identity::AppId;

/// Duration of one hop.
pub const HOP_MS: u64 = 620;
/// Launch bounce height, in icon heights.
pub const LAUNCH_HEIGHT: f32 = 0.5;
/// Attention bounce height, in icon heights.
pub const ATTENTION_HEIGHT: f32 = 0.65;
/// Number of hops for an attention request.
pub const ATTENTION_HOPS: u32 = 3;
/// Launch bounce stops after this long even without a window.
pub const LAUNCH_MAX_MS: u64 = 8_000;
/// At most one attention round per app in this window (DK-14 fix).
pub const ATTENTION_INTERVAL_MS: u64 = 30_000;

/// Height of a hop at phase `p` in `[0, 1]`: a parabola, decelerating up and accelerating down.
pub fn hop_height(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    4.0 * p * (1.0 - p)
}

/// A fixed number of hops: attention requests and new notifications.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounce {
    pub hops: u32,
    pub height: f32,
    pub start_ms: u64,
}

impl Bounce {
    pub fn attention(now_ms: u64) -> Self {
        Self {
            hops: ATTENTION_HOPS,
            height: ATTENTION_HEIGHT,
            start_ms: now_ms,
        }
    }

    pub fn notification(now_ms: u64) -> Self {
        Self {
            hops: 1,
            height: ATTENTION_HEIGHT,
            start_ms: now_ms,
        }
    }

    /// Offset in icon heights at `now_ms`, or `None` once finished.
    pub fn offset(&self, now_ms: u64) -> Option<f32> {
        let t = now_ms.saturating_sub(self.start_ms);
        let hop = t / HOP_MS;
        (hop < self.hops as u64)
            .then(|| hop_height((t % HOP_MS) as f32 / HOP_MS as f32) * self.height)
    }
}

/// Launch bounce: until the app's first window appears (finishing the current hop) or 8 s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchBounce {
    start_ms: u64,
    stop_after_hop: Option<u64>,
}

impl LaunchBounce {
    pub fn new(now_ms: u64) -> Self {
        Self {
            start_ms: now_ms,
            stop_after_hop: None,
        }
    }

    pub fn window_appeared(&mut self, now_ms: u64) {
        if self.stop_after_hop.is_none() {
            let hop = now_ms.saturating_sub(self.start_ms) / HOP_MS;
            self.stop_after_hop = Some(hop + 1);
        }
    }

    pub fn offset(&self, now_ms: u64) -> Option<f32> {
        let t = now_ms.saturating_sub(self.start_ms);
        if t >= LAUNCH_MAX_MS {
            return None;
        }
        let hop = t / HOP_MS;
        if self.stop_after_hop.is_some_and(|s| hop >= s) {
            return None;
        }
        Some(hop_height((t % HOP_MS) as f32 / HOP_MS as f32) * LAUNCH_HEIGHT)
    }
}

/// Rate limit for attention bounces: one round per app per 30 s, and nothing when the user
/// turned notification bounces off.
#[derive(Debug, Default)]
pub struct AttentionLimiter {
    last: HashMap<AppId, u64>,
}

impl AttentionLimiter {
    pub fn allow(&mut self, app: &AppId, now_ms: u64, enabled: bool) -> bool {
        if !enabled {
            return false;
        }
        match self.last.get(app) {
            Some(&t) if now_ms.saturating_sub(t) < ATTENTION_INTERVAL_MS => false,
            _ => {
                self.last.insert(app.clone(), now_ms);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parabola() {
        assert_eq!(hop_height(0.0), 0.0);
        assert_eq!(hop_height(1.0), 0.0);
        assert!((hop_height(0.5) - 1.0).abs() < 1e-6);
        // Rising part slows down: the first tenth climbs more than the next tenth.
        assert!(hop_height(0.1) - hop_height(0.0) > hop_height(0.2) - hop_height(0.1));
    }

    #[test]
    fn attention_hops_end() {
        let b = Bounce::attention(0);
        assert!(b.offset(HOP_MS * 2 + 100).is_some());
        assert!(b.offset(HOP_MS * 3).is_none());
    }

    // DK-14b: stops within one hop of the window appearing; DK-14 8 s cap.
    #[test]
    fn launch_bounce_stops() {
        let mut b = LaunchBounce::new(0);
        assert!(b.offset(5_000).is_some());
        b.window_appeared(1_000); // in hop 1
        assert!(b.offset(1_200).is_some()); // still finishing hop 1
        assert!(b.offset(2 * HOP_MS).is_none());
        let b = LaunchBounce::new(0);
        assert!(b.offset(LAUNCH_MAX_MS).is_none());
    }

    // DK-14a: a request every second for 2 minutes bounces at most 4 rounds.
    #[test]
    fn attention_rate_limit() {
        let mut l = AttentionLimiter::default();
        let app = AppId::Exe("x".into());
        let rounds = (0..120).filter(|s| l.allow(&app, s * 1000, true)).count();
        assert!(rounds <= 4, "{rounds}");
        let mut l = AttentionLimiter::default();
        assert!(!l.allow(&app, 0, false));
    }
}

//! Auto-hide state machine (DK-62).

use crate::geometry::{Edge, Point, Rect};
use crate::settings::AutoHide;

/// Show/hide animation duration (DK-62: 0.32 s, slow–fast–slow).
pub const ANIMATION_MS: f32 = 320.0;
/// Idle polling interval once nothing is animating (DK-62).
pub const IDLE_POLL_MS: u64 = 100;

/// Smoothstep: slow start, fast middle, slow end.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Inputs sampled each tick.
#[derive(Debug, Clone, Copy)]
pub struct HideInputs {
    pub mode: AutoHide,
    pub cursor: Point,
    /// Monitor the Dock lives on.
    pub monitor: Rect,
    pub edge: Edge,
    /// Dock thickness plus 30 pt, in pixels: the "keep showing" distance from the edge.
    pub keep_distance_px: i32,
    /// A mouse button is held on the Dock.
    pub pressed: bool,
    /// Smart mode: a foreground window overlaps the Dock area (see `smart_hide`).
    pub window_overlaps: bool,
    /// A Dock menu is open or a drag is in progress.
    pub busy: bool,
}

fn distance_from_edge(i: &HideInputs) -> Option<i32> {
    let m = i.monitor;
    let c = i.cursor;
    let along_ok = match i.edge {
        Edge::Bottom | Edge::Top => c.x >= m.left && c.x < m.right,
        Edge::Left | Edge::Right => c.y >= m.top && c.y < m.bottom,
    };
    if !along_ok {
        return None;
    }
    Some(match i.edge {
        Edge::Bottom => m.bottom - 1 - c.y,
        Edge::Top => c.y - m.top,
        Edge::Left => c.x - m.left,
        Edge::Right => m.right - 1 - c.x,
    })
}

/// Auto-hide controller. `progress` is 1 when fully shown and 0 when fully hidden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoHideState {
    pub progress: f32,
    pub target_shown: bool,
}

impl Default for AutoHideState {
    fn default() -> Self {
        Self {
            progress: 1.0,
            target_shown: true,
        }
    }
}

impl AutoHideState {
    /// Decide whether the Dock should be shown.
    pub fn want_shown(&self, i: &HideInputs) -> bool {
        if i.busy || i.pressed {
            return true;
        }
        match i.mode {
            AutoHide::Off => true,
            AutoHide::Never => false,
            AutoHide::Always | AutoHide::Smart => {
                let dist = distance_from_edge(i);
                let at_edge = dist.is_some_and(|d| d <= 1);
                let near = dist.is_some_and(|d| d < i.keep_distance_px);
                if at_edge || (self.target_shown && self.progress > 0.0 && near) {
                    return true;
                }
                if i.mode == AutoHide::Smart {
                    return !i.window_overlaps;
                }
                false
            }
        }
    }

    /// Advance by `dt_ms`. Returns whether an animation is running (draw every frame) or the
    /// Dock is at rest (poll every 100 ms).
    pub fn tick(&mut self, i: &HideInputs, dt_ms: f32) -> bool {
        self.target_shown = self.want_shown(i);
        let target = if self.target_shown { 1.0 } else { 0.0 };
        let step = dt_ms / ANIMATION_MS;
        if self.progress < target {
            self.progress = (self.progress + step).min(1.0);
        } else if self.progress > target {
            self.progress = (self.progress - step).max(0.0);
        }
        self.progress != target
    }

    /// Eased visible fraction for drawing.
    pub fn visible_fraction(&self) -> f32 {
        ease_in_out(self.progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(mode: AutoHide, y: i32) -> HideInputs {
        HideInputs {
            mode,
            cursor: Point::new(500, y),
            monitor: Rect::new(0, 0, 1920, 1080),
            edge: Edge::Bottom,
            keep_distance_px: 94,
            pressed: false,
            window_overlaps: false,
            busy: false,
        }
    }

    // DK-62a: reaching the edge shows the Dock fully within 0.4 s.
    #[test]
    fn always_mode_shows_at_edge() {
        let mut s = AutoHideState {
            progress: 0.0,
            target_shown: false,
        };
        let i = inputs(AutoHide::Always, 1079);
        let mut t = 0.0;
        while s.tick(&i, 16.7) {
            t += 16.7;
        }
        assert!(t <= 400.0, "{t}");
        assert_eq!(s.progress, 1.0);
        // Moving away but staying near keeps it shown.
        assert!(s.want_shown(&inputs(AutoHide::Always, 1000)));
        // Far away hides.
        let far = inputs(AutoHide::Always, 500);
        s.tick(&far, 16.7);
        assert!(!s.target_shown);
    }

    #[test]
    fn smart_mode_follows_overlap() {
        let s = AutoHideState::default();
        let mut i = inputs(AutoHide::Smart, 300);
        assert!(s.want_shown(&i));
        i.window_overlaps = true;
        let s = AutoHideState {
            progress: 0.0,
            target_shown: false,
        };
        assert!(!s.want_shown(&i));
        i.cursor.y = 1079;
        assert!(s.want_shown(&i));
    }

    #[test]
    fn off_and_never() {
        let s = AutoHideState::default();
        assert!(s.want_shown(&inputs(AutoHide::Off, 0)));
        assert!(!s.want_shown(&inputs(AutoHide::Never, 1079)));
    }

    #[test]
    fn cursor_on_other_monitor_does_not_show() {
        let s = AutoHideState {
            progress: 0.0,
            target_shown: false,
        };
        let mut i = inputs(AutoHide::Always, 1079);
        i.cursor.x = 2500;
        assert!(!s.want_shown(&i));
    }

    #[test]
    fn easing_endpoints() {
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6);
    }
}

//! Work area, full-screen detection and keeping windows out of the bars (spec 02).

use crate::geometry::{Edge, Rect};

/// Space reserved on one monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reservation {
    /// Menu bar height in pixels (0 when hidden or auto-hiding).
    pub top: i32,
    /// Dock reservation: edge and thickness in pixels.
    pub dock: Option<(Edge, i32)>,
}

/// Work area = monitor minus menu bar and Dock reservations (TBW-10).
pub fn compute(monitor: Rect, r: &Reservation) -> Rect {
    let mut w = monitor;
    w.top += r.top.max(0);
    if let Some((edge, px)) = r.dock {
        let px = px.max(0);
        match edge {
            Edge::Bottom => w.bottom -= px,
            Edge::Left => w.left += px,
            Edge::Right => w.right -= px,
            Edge::Top => w.top += px,
        }
    }
    if w.is_empty() {
        monitor
    } else {
        w
    }
}

/// Limits how often external work-area changes are answered (TBW-12: at most 8 per second).
#[derive(Debug, Default)]
pub struct ReapplyThrottle {
    window_start_ms: u64,
    count: u32,
}

impl ReapplyThrottle {
    pub const MAX_PER_SECOND: u32 = 8;

    pub fn allow(&mut self, now_ms: u64) -> bool {
        if now_ms.saturating_sub(self.window_start_ms) >= 1000 {
            self.window_start_ms = now_ms;
            self.count = 0;
        }
        if self.count < Self::MAX_PER_SECOND {
            self.count += 1;
            true
        } else {
            false
        }
    }
}

/// Facts about the foreground window for full-screen detection (TBW-20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForegroundFacts {
    pub visible: bool,
    pub minimized: bool,
    pub is_shell_desktop_or_taskbar: bool,
    pub maximized: bool,
    pub has_caption: bool,
    pub rect: Rect,
}

/// Whether the foreground window is full screen on `monitor`.
pub fn is_full_screen(f: &ForegroundFacts, monitor: Rect) -> bool {
    f.visible
        && !f.minimized
        && !f.is_shell_desktop_or_taskbar
        && !(f.maximized && f.has_caption)
        && f.rect.covers(&monitor)
}

/// Facts for keeping a window out of the reserved areas (TBW-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovableFacts {
    pub rect: Rect,
    /// Maximized, minimized, full screen, tool, topmost, no-activate, child, caption-less popup
    /// without a sizing border, or a shell window: never moved.
    pub excluded: bool,
}

/// Where to slide a window that pokes into the menu bar or Dock area, or `None` to leave it.
/// A window bigger than the work area is only moved so its title bar is below the menu bar.
pub fn keep_inside(f: &MovableFacts, work: Rect) -> Option<Rect> {
    if f.excluded {
        return None;
    }
    let r = f.rect;
    let mut dx = 0;
    let mut dy = 0;
    if r.width() <= work.width() {
        if r.left < work.left {
            dx = work.left - r.left;
        } else if r.right > work.right {
            dx = work.right - r.right;
        }
    }
    if r.height() <= work.height() {
        if r.top < work.top {
            dy = work.top - r.top;
        } else if r.bottom > work.bottom {
            dy = work.bottom - r.bottom;
        }
    } else if r.top < work.top {
        dy = work.top - r.top;
    }
    (dx != 0 || dy != 0).then(|| r.offset(dx, dy))
}

/// Slide duration for [`keep_inside`] (TBW-13: about 0.18 s, fast then slow).
pub const SLIDE_MS: f32 = 180.0;

/// Ease-out cubic: fast start, slow end.
pub fn ease_out(t: f32) -> f32 {
    let t = 1.0 - t.clamp(0.0, 1.0);
    1.0 - t * t * t
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rect = Rect::new(0, 0, 1920, 1080);

    // TBW-10a / TBW-10b.
    #[test]
    fn work_area() {
        let r = Reservation {
            top: 24,
            dock: Some((Edge::Bottom, 74)),
        };
        assert_eq!(compute(MON, &r), Rect::new(0, 24, 1920, 1006));
        let r = Reservation {
            top: 24,
            dock: Some((Edge::Left, 74)),
        };
        assert_eq!(compute(MON, &r), Rect::new(74, 24, 1920, 1080));
        assert_eq!(compute(MON, &Reservation::default()), MON);
    }

    #[test]
    fn throttle() {
        let mut t = ReapplyThrottle::default();
        let n = (0..20).filter(|i| t.allow(1000 + i * 10)).count();
        assert_eq!(n, 8);
        assert!(t.allow(2001));
    }

    // TBW-20b/c.
    #[test]
    fn full_screen() {
        let mut f = ForegroundFacts {
            visible: true,
            minimized: false,
            is_shell_desktop_or_taskbar: false,
            maximized: false,
            has_caption: false,
            rect: MON,
        };
        assert!(is_full_screen(&f, MON));
        f.maximized = true;
        f.has_caption = true;
        assert!(!is_full_screen(&f, MON));
        f.maximized = false;
        f.rect = Rect::new(0, 0, 1920, 1000);
        assert!(!is_full_screen(&f, MON));
        // Second monitor: covers it.
        f.rect = Rect::new(1920, 0, 3840, 1080);
        assert!(is_full_screen(&f, Rect::new(1920, 0, 3840, 1080)));
        assert!(!is_full_screen(&f, MON));
    }

    // TBW-13a.
    #[test]
    fn slide_back() {
        let work = Rect::new(0, 24, 1920, 1006);
        let f = MovableFacts {
            rect: Rect::new(100, -10, 900, 590),
            excluded: false,
        };
        assert_eq!(keep_inside(&f, work), Some(Rect::new(100, 24, 900, 624)));
        let big = MovableFacts {
            rect: Rect::new(0, 0, 1920, 1200),
            excluded: false,
        };
        assert_eq!(keep_inside(&big, work).map(|r| r.top), Some(24));
        let ok = MovableFacts {
            rect: Rect::new(100, 100, 500, 500),
            excluded: false,
        };
        assert_eq!(keep_inside(&ok, work), None);
        let ex = MovableFacts {
            rect: Rect::new(100, -10, 900, 590),
            excluded: true,
        };
        assert_eq!(keep_inside(&ex, work), None);
    }
}

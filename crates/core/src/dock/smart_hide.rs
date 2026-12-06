//! "Smart" auto-hide: does a foreground window cover the Dock? (DK-63)

use crate::geometry::Rect;

/// A candidate window (already restricted to the foreground app's process or program).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// DWM extended frame bounds (no shadow).
    pub frame: Rect,
    pub visible: bool,
    pub minimized: bool,
    pub cloaked: bool,
    /// Shell, tool, no-activate or click-through (layered + transparent) window.
    pub excluded_style: bool,
}

/// What is in the foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foreground {
    /// An app window; candidates are its app's windows.
    App,
    /// Desktop or a Mindoms window: the Dock shows.
    DesktopOrShell,
}

/// Grace period during which an app launched from the Dock is still treated as foreground when
/// the desktop briefly takes focus (DK-63 exception).
pub const LAUNCH_FOCUS_GRACE_MS: u64 = 15_000;

/// Whether the Dock should hide in smart mode. `dock_area` is the Dock's shown rectangle.
/// `recent_launch` carries the topmost window rects of an app launched from the Dock within
/// the grace period, used when the desktop has focus.
pub fn overlaps(
    dock_area: Rect,
    fg: Foreground,
    candidates: &[Candidate],
    recent_launch: Option<&[Candidate]>,
) -> bool {
    let hits = |list: &[Candidate]| {
        list.iter().any(|c| {
            c.visible
                && !c.minimized
                && !c.cloaked
                && !c.excluded_style
                && c.frame.intersects(&dock_area)
        })
    };
    match fg {
        Foreground::App => hits(candidates),
        Foreground::DesktopOrShell => recent_launch.is_some_and(hits),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCK: Rect = Rect::new(600, 1000, 1300, 1075);

    fn win(r: Rect) -> Candidate {
        Candidate {
            frame: r,
            visible: true,
            minimized: false,
            cloaked: false,
            excluded_style: false,
        }
    }

    // DK-63a: a small foreground window does not hide the Dock even if a background window is
    // maximized (background windows are never candidates).
    #[test]
    fn small_foreground_shows() {
        assert!(!overlaps(
            DOCK,
            Foreground::App,
            &[win(Rect::new(100, 100, 500, 500))],
            None
        ));
    }

    // DK-63b.
    #[test]
    fn touching_window_hides() {
        assert!(overlaps(
            DOCK,
            Foreground::App,
            &[win(Rect::new(500, 600, 900, 1001))],
            None
        ));
        let mut m = win(Rect::new(0, 0, 1920, 1080));
        m.minimized = true;
        assert!(!overlaps(DOCK, Foreground::App, &[m], None));
    }

    // DK-63c: Chrome launched from the Dock, desktop briefly focused.
    #[test]
    fn launch_exception() {
        let chrome = [win(Rect::new(0, 0, 1920, 1080))];
        assert!(overlaps(
            DOCK,
            Foreground::DesktopOrShell,
            &[],
            Some(&chrome)
        ));
        assert!(!overlaps(DOCK, Foreground::DesktopOrShell, &[], None));
    }
}

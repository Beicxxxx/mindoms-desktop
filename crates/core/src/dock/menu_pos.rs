//! Where Dock menus appear (DK-27): measured size, centred on the icon, 8 pt off the Dock.

use crate::geometry::{Point, Rect};
use crate::settings::DockPosition;

/// Top-left corner for a menu of `size` (w, h) opened from `icon` on a Dock whose background
/// is `dock`. `gap` is 8 pt in pixels. The result is kept inside `monitor`.
pub fn menu_origin(
    size: (i32, i32),
    icon: Rect,
    dock: Rect,
    position: DockPosition,
    gap: i32,
    monitor: Rect,
) -> Point {
    let (w, h) = size;
    let c = icon.center();
    let (mut x, mut y) = match position {
        DockPosition::Bottom => (c.x - w / 2, dock.top - gap - h),
        DockPosition::Left => (dock.right + gap, c.y - h / 2),
        DockPosition::Right => (dock.left - gap - w, c.y - h / 2),
    };
    x = x.clamp(monitor.left, (monitor.right - w).max(monitor.left));
    y = y.clamp(monitor.top, (monitor.bottom - h).max(monitor.top));
    Point::new(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rect = Rect::new(0, 0, 1920, 1080);

    // DK-27a: bottom edge 8 pt above the Dock, centred on the icon.
    #[test]
    fn bottom() {
        let dock = Rect::new(600, 1000, 1300, 1075);
        let icon = Rect::new(700, 1008, 748, 1056);
        let p = menu_origin((240, 400), icon, dock, DockPosition::Bottom, 8, MON);
        assert_eq!(p.y + 400, 992);
        assert_eq!(p.x + 120, 724);
    }

    #[test]
    fn sides_and_clamping() {
        let dock = Rect::new(5, 300, 80, 800);
        let icon = Rect::new(18, 310, 66, 358);
        let p = menu_origin((200, 400), icon, dock, DockPosition::Left, 8, MON);
        assert_eq!(p.x, 88);
        assert_eq!(p.y, 334 - 200);
        let dock = Rect::new(600, 1000, 1300, 1075);
        let icon = Rect::new(0, 1008, 48, 1056);
        let p = menu_origin((240, 400), icon, dock, DockPosition::Bottom, 8, MON);
        assert_eq!(p.x, 0);
    }
}

//! Dock geometry: size, auto-shrink, placement and reserved work-area thickness
//! (DK-03, DK-11, DK-61, DK-65).

use crate::geometry::{pt_to_px, Rect};
use crate::settings::{AutoHide, Dock, DockPosition};

/// Proportions from the design tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockMetrics {
    /// Padding between icon and background edge, as a fraction of the icon size (each side).
    pub padding_ratio: f32,
    /// Separator slot width as a fraction of the icon size.
    pub separator_ratio: f32,
    /// Minimum icon size when shrinking (DK-11).
    pub min_icon: f32,
    /// Margin kept free along the Dock axis when shrinking (DK-11: 16 pt).
    pub shrink_margin: f32,
}

impl Default for DockMetrics {
    fn default() -> Self {
        Self {
            padding_ratio: crate::tokens::DOCK_PADDING_RATIO.value,
            separator_ratio: crate::tokens::DOCK_SEPARATOR_RATIO.value,
            min_icon: 16.0,
            shrink_margin: 16.0,
        }
    }
}

/// Length of the Dock along its axis in pt, for `items` slots of which `separators` are
/// separators.
pub fn axis_length(
    items: usize,
    separators: usize,
    icon: f32,
    spacing: f32,
    m: &DockMetrics,
) -> f32 {
    let icons = items.saturating_sub(separators) as f32;
    let seps = separators as f32;
    let slots = icons * icon + seps * icon * m.separator_ratio;
    let gaps = items.saturating_sub(1) as f32 * spacing;
    slots + gaps + 2.0 * icon * m.padding_ratio
}

/// Icon size actually used: the configured size, or smaller until everything fits (DK-11).
/// `available` is the usable length along the axis in pt.
pub fn fitted_icon_size(
    items: usize,
    separators: usize,
    configured: f32,
    spacing: f32,
    available: f32,
    m: &DockMetrics,
) -> f32 {
    let limit = available - m.shrink_margin;
    if axis_length(items, separators, configured, spacing, m) <= limit {
        return configured;
    }
    // axis_length is linear in icon size: a*icon + b.
    let icons = items.saturating_sub(separators) as f32;
    let a = icons + separators as f32 * m.separator_ratio + 2.0 * m.padding_ratio;
    let b = items.saturating_sub(1) as f32 * spacing;
    if a <= 0.0 {
        return configured;
    }
    ((limit - b) / a).clamp(m.min_icon, configured)
}

/// Thickness of the Dock background across its axis, in pt.
pub fn thickness(icon: f32, m: &DockMetrics) -> f32 {
    icon * (1.0 + 2.0 * m.padding_ratio)
}

/// Space the Dock reserves from the work area on its edge, in pixels (DK-61).
pub fn reserved_px(settings: &Dock, icon: f32, dpi: u32, m: &DockMetrics) -> i32 {
    match settings.autohide {
        AutoHide::Always | AutoHide::Smart | AutoHide::Never => 0,
        AutoHide::Off => pt_to_px(
            thickness(icon, m) + settings.effective_edge_offset() + settings.maximized_gap,
            dpi,
        ),
    }
}

/// Background rectangle of the Dock on `monitor` (pixels). `menubar_bottom` is the y of the
/// menu bar's lower edge on that monitor (side docks start below it, DK-65).
pub fn background_rect(
    monitor: Rect,
    menubar_bottom: i32,
    position: DockPosition,
    length_pt: f32,
    thickness_pt: f32,
    edge_offset_pt: f32,
    dpi: u32,
) -> Rect {
    let len = pt_to_px(length_pt, dpi);
    let th = pt_to_px(thickness_pt, dpi);
    let off = pt_to_px(edge_offset_pt, dpi);
    match position {
        DockPosition::Bottom => {
            let x = monitor.left + (monitor.width() - len) / 2;
            Rect::from_xywh(x, monitor.bottom - off - th, len, th)
        }
        DockPosition::Left | DockPosition::Right => {
            let top = menubar_bottom.max(monitor.top);
            let avail = monitor.bottom - top;
            let y = top + (avail - len).max(0) / 2;
            let x = if position == DockPosition::Left {
                monitor.left + off
            } else {
                monitor.right - off - th
            };
            Rect::from_xywh(x, y, th, len.min(avail))
        }
    }
}

/// Usable length along the axis in pt, for the auto-shrink calculation.
pub fn available_length_pt(
    monitor: Rect,
    menubar_bottom: i32,
    position: DockPosition,
    dpi: u32,
) -> f32 {
    let px = match position {
        DockPosition::Bottom => monitor.width(),
        DockPosition::Left | DockPosition::Right => {
            monitor.bottom - menubar_bottom.max(monitor.top)
        }
    };
    crate::geometry::px_to_pt(px, dpi)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> DockMetrics {
        DockMetrics::default()
    }

    #[test]
    fn fits_without_shrinking() {
        assert_eq!(fitted_icon_size(10, 1, 48.0, 0.0, 1920.0, &m()), 48.0);
    }

    // DK-11a: 40 apps on a 1366 px screen.
    #[test]
    fn shrinks_to_fit_and_restores() {
        let s = fitted_icon_size(45, 1, 48.0, 0.0, 1366.0, &m());
        assert!((16.0..48.0).contains(&s));
        assert!(axis_length(45, 1, s, 0.0, &m()) <= 1366.0 - 16.0 + 0.01);
        assert_eq!(fitted_icon_size(25, 1, 48.0, 0.0, 1366.0, &m()), 48.0);
        // Never below 16 pt.
        assert_eq!(fitted_icon_size(500, 1, 48.0, 0.0, 1366.0, &m()), 16.0);
    }

    // DK-61: reserved thickness; zero when auto-hiding.
    #[test]
    fn reserved_thickness() {
        let mut d = Dock::default();
        let r = reserved_px(&d, 48.0, 96, &m());
        // 48 * 1.35 = 64.8, + 4.8 edge, + 4 gap = 73.6 -> 74
        assert_eq!(r, 74);
        d.autohide = AutoHide::Always;
        assert_eq!(reserved_px(&d, 48.0, 96, &m()), 0);
    }

    // DK-03a / DK-65: side dock centred below the menu bar.
    #[test]
    fn placement() {
        let mon = Rect::new(0, 0, 1920, 1080);
        let b = background_rect(mon, 24, DockPosition::Bottom, 600.0, 64.0, 5.0, 96);
        assert_eq!(b, Rect::from_xywh(660, 1080 - 5 - 64, 600, 64));
        let l = background_rect(mon, 24, DockPosition::Left, 600.0, 64.0, 5.0, 96);
        assert_eq!(l.left, 5);
        assert_eq!(l.top, 24 + (1056 - 600) / 2);
        let big = background_rect(mon, 24, DockPosition::Right, 5000.0, 64.0, 5.0, 96);
        assert!(big.top >= 24);
        assert_eq!(big.right, 1915);
    }
}

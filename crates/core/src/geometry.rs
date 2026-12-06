//! Points, rectangles and DPI conversion.
//!
//! Sizes in the specs are in pt: at 100 % scaling (96 DPI) 1 pt = 1 pixel. A value is converted
//! with the effective DPI of the monitor its window is on and rounded to whole pixels.

use serde::{Deserialize, Serialize};

/// The DPI that corresponds to 100 % scaling on Windows.
pub const BASE_DPI: u32 = 96;

/// Convert a length in pt to whole pixels at `dpi`, rounding to the nearest pixel.
pub fn pt_to_px(pt: f32, dpi: u32) -> i32 {
    (pt * dpi as f32 / BASE_DPI as f32).round() as i32
}

/// Convert a pixel length at `dpi` back to pt.
pub fn px_to_pt(px: i32, dpi: u32) -> f32 {
    px as f32 * BASE_DPI as f32 / dpi.max(1) as f32
}

/// A point in physical screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// A rectangle in physical screen pixels. `right` and `bottom` are exclusive, as in Win32 `RECT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn from_xywh(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self::new(x, y, x + w, y + h)
    }

    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub const fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub const fn contains(&self, p: Point) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }

    /// Whether `self` fully covers `other`.
    pub const fn covers(&self, other: &Rect) -> bool {
        self.left <= other.left
            && self.top <= other.top
            && self.right >= other.right
            && self.bottom >= other.bottom
    }

    /// The overlapping area, or `None` when the rectangles do not overlap.
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        let r = Rect::new(
            self.left.max(other.left),
            self.top.max(other.top),
            self.right.min(other.right),
            self.bottom.min(other.bottom),
        );
        (!r.is_empty()).then_some(r)
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.intersection(other).is_some()
    }

    pub const fn center(&self) -> Point {
        Point::new(self.left + self.width() / 2, self.top + self.height() / 2)
    }

    pub const fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(
            self.left + dx,
            self.top + dy,
            self.right + dx,
            self.bottom + dy,
        )
    }
}

/// A screen edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pt_conversion_rounds() {
        assert_eq!(pt_to_px(24.0, 96), 24);
        assert_eq!(pt_to_px(24.0, 144), 36);
        assert_eq!(pt_to_px(25.0, 120), 31); // 31.25
        assert_eq!(pt_to_px(26.0, 120), 33); // 32.5 rounds away from zero
        assert!((px_to_pt(36, 144) - 24.0).abs() < 1e-6);
    }

    #[test]
    fn rect_ops() {
        let a = Rect::new(0, 0, 100, 100);
        let b = Rect::new(50, 50, 150, 150);
        assert_eq!(a.intersection(&b), Some(Rect::new(50, 50, 100, 100)));
        assert!(!a.intersects(&Rect::new(100, 0, 200, 100)));
        assert!(a.covers(&Rect::new(10, 10, 20, 20)));
        assert!(a.contains(Point::new(99, 99)));
        assert!(!a.contains(Point::new(100, 0)));
    }
}

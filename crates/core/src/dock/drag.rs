//! Dragging Dock icons to reorder, pin or remove them (DK-30).

/// Distance in pt the pointer must move before a press becomes a drag.
pub const DRAG_THRESHOLD_PT: f32 = 6.0;
/// Distance off the Dock (in icon sizes) beyond which a drop removes the item.
pub const REMOVE_DISTANCE_ICONS: f32 = 1.2;

/// Where the dragged item came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragSource {
    /// A pinned app at index `i` within the pinned region.
    Pinned(usize),
    /// A running, unpinned app.
    Running,
}

/// Geometry of the pinned region along the Dock axis, in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct PinnedRegion {
    /// Centre positions of the pinned slots, in order, measured along the axis (excluding the
    /// dragged item's own slot).
    pub centers: Vec<i32>,
    /// Axis position where the pinned region starts (after file manager and launcher).
    pub start: i32,
    /// Axis position where it ends.
    pub end: i32,
    /// Slot pitch in pixels (icon size + spacing).
    pub pitch: i32,
}

/// The result of dropping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropResult {
    /// Move a pinned item to `index` in the pinned list (index excludes the item itself).
    Reorder(usize),
    /// Unpin with the "poof" animation.
    Remove,
    /// Pin a running app at `index`.
    Pin(usize),
    /// Leave everything as it was.
    Nothing,
}

/// Insertion index among `centers` for pointer position `pos` along the axis.
pub fn insertion_index(centers: &[i32], pos: i32) -> usize {
    centers.iter().take_while(|&&c| pos > c).count()
}

/// Whether the pointer is far enough off the Dock to remove the item. `off_dock` is the
/// distance in pixels from the Dock's inner edge toward the screen centre.
pub fn is_removal(off_dock_px: i32, icon_px: i32) -> bool {
    off_dock_px as f32 > REMOVE_DISTANCE_ICONS * icon_px as f32
}

/// Decide the drop outcome (DK-30).
pub fn drop_result(
    source: DragSource,
    region: &PinnedRegion,
    pos_along: i32,
    off_dock_px: i32,
    icon_px: i32,
) -> DropResult {
    let removal = is_removal(off_dock_px, icon_px);
    match source {
        DragSource::Pinned(_) if removal => DropResult::Remove,
        DragSource::Pinned(_) => DropResult::Reorder(insertion_index(&region.centers, pos_along)),
        DragSource::Running => {
            if removal {
                return DropResult::Nothing;
            }
            // Only when dropped over (or right next to) the pinned region.
            let near = pos_along >= region.start - region.pitch / 2
                && pos_along <= region.end + region.pitch / 2;
            if near {
                DropResult::Pin(insertion_index(&region.centers, pos_along))
            } else {
                DropResult::Nothing
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region() -> PinnedRegion {
        // Three remaining pinned slots at 200, 264, 328 (pitch 64).
        PinnedRegion {
            centers: vec![200, 264, 328],
            start: 168,
            end: 360,
            pitch: 64,
        }
    }

    // DK-30a: third pinned app dragged before the first.
    #[test]
    fn reorder() {
        assert_eq!(
            drop_result(DragSource::Pinned(2), &region(), 170, 0, 48),
            DropResult::Reorder(0)
        );
        assert_eq!(
            drop_result(DragSource::Pinned(0), &region(), 300, 10, 48),
            DropResult::Reorder(2)
        );
        assert_eq!(
            drop_result(DragSource::Pinned(0), &region(), 999, 0, 48),
            DropResult::Reorder(3)
        );
    }

    // DK-30b.
    #[test]
    fn remove_when_dragged_off() {
        assert_eq!(
            drop_result(DragSource::Pinned(1), &region(), 264, 58, 48),
            DropResult::Remove
        );
        assert_eq!(
            drop_result(DragSource::Pinned(1), &region(), 264, 57, 48),
            DropResult::Reorder(1)
        );
    }

    #[test]
    fn running_app_pins_only_near_region() {
        assert_eq!(
            drop_result(DragSource::Running, &region(), 230, 0, 48),
            DropResult::Pin(1)
        );
        assert_eq!(
            drop_result(DragSource::Running, &region(), 900, 0, 48),
            DropResult::Nothing
        );
        assert_eq!(
            drop_result(DragSource::Running, &region(), 230, 200, 48),
            DropResult::Nothing
        );
    }
}

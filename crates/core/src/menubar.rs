//! Menu bar layout and behaviour rules (spec 04).

use crate::geometry::pt_to_px;

/// Layout constants in pt. Values come from the design tokens (see `tokens`), except where the
/// spec fixes them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutMetrics {
    pub left_margin: f32,
    pub logo_width: f32,
    /// Extra width added to every title's text width (MB-02: text width + 20 pt).
    pub title_padding: f32,
    /// Left indent of the app name text inside its slot (MB-02: 10 pt).
    pub app_name_indent: f32,
    pub right_margin: f32,
    /// Horizontal padding on each side of a status item.
    pub status_item_padding: f32,
    /// Minimum gap between the last menu title and the first status item (MB-02: 8 pt).
    pub min_gap: f32,
    /// Minimum gap kept between tray icons and the menus (MB-24: 60 pt).
    pub tray_keep_away: f32,
    pub overflow_button_width: f32,
}

impl Default for LayoutMetrics {
    fn default() -> Self {
        use crate::tokens as t;
        Self {
            left_margin: t::MENU_BAR_LEFT_MARGIN.value,
            logo_width: t::MENU_BAR_LOGO_WIDTH.value,
            title_padding: t::MENU_BAR_TITLE_PADDING.value,
            app_name_indent: 10.0,
            right_margin: t::MENU_BAR_RIGHT_MARGIN.value,
            status_item_padding: t::MENU_BAR_STATUS_PADDING.value,
            min_gap: 8.0,
            tray_keep_away: 60.0,
            overflow_button_width: 28.0,
        }
    }
}

/// Measured content, in pixels at the bar's DPI.
#[derive(Debug, Clone, Default)]
pub struct LayoutInput {
    pub bar_width: i32,
    pub dpi: u32,
    pub app_name_text: i32,
    pub title_texts: Vec<i32>,
    /// Status items from right to left (clock first), icon or text widths.
    pub status_contents: Vec<i32>,
    /// Tray icon widths, oldest first. Icons are placed right to left, so the newest ends up
    /// furthest left (MB-24); when space runs out the newest go to the overflow list.
    pub tray_icons: Vec<i32>,
    /// Some tray icons are hidden by the user (forces the overflow button).
    pub has_hidden_tray: bool,
}

/// A horizontal slot `[x, x + w)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub x: i32,
    pub w: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layout {
    pub logo: Option<Slot>,
    pub app_name: Option<Slot>,
    /// Slots for the titles that fit, in order; titles beyond `titles.len()` are not shown.
    pub titles: Vec<Slot>,
    /// Status item slots, right to left, matching `status_contents`.
    pub status: Vec<Slot>,
    /// Slots for the tray icons that fit, in input order (oldest first, right to left).
    pub tray: Vec<Slot>,
    pub overflow: Option<Slot>,
}

/// Lay out one menu bar (MB-02, MB-24).
pub fn layout(input: &LayoutInput, m: &LayoutMetrics) -> Layout {
    let px = |pt: f32| pt_to_px(pt, input.dpi);
    let mut out = Layout::default();

    // Right side, right to left.
    let mut right = input.bar_width - px(m.right_margin);
    let pad = px(m.status_item_padding);
    for &c in &input.status_contents {
        let w = c + 2 * pad;
        right -= w;
        out.status.push(Slot { x: right, w });
    }

    // Left side.
    let mut x = px(m.left_margin);
    let logo = Slot {
        x,
        w: px(m.logo_width),
    };
    out.logo = Some(logo);
    x += logo.w;
    let name = Slot {
        x,
        w: input.app_name_text + px(m.title_padding),
    };
    let left_limit = right - px(m.min_gap);
    if name.x + name.w <= left_limit {
        out.app_name = Some(name);
        x += name.w;
        for &t in &input.title_texts {
            let w = t + px(m.title_padding);
            if x + w > left_limit {
                break;
            }
            out.titles.push(Slot { x, w });
            x += w;
        }
    }
    let menus_end = x;

    // Tray icons, oldest first, leftwards from the status items.
    let tray_limit = menus_end + px(m.tray_keep_away);
    let overflow_w = px(m.overflow_button_width);
    let mut tray_right = right;
    let mut all_fit = true;
    for (i, &iw) in input.tray_icons.iter().enumerate() {
        let w = iw + 2 * pad;
        let remaining_after = input.tray_icons.len() - i - 1;
        // Leave room for the overflow button if anything will be left out.
        let reserve = if remaining_after > 0 || input.has_hidden_tray {
            overflow_w
        } else {
            0
        };
        if tray_right - w - reserve < tray_limit {
            all_fit = false;
            break;
        }
        tray_right -= w;
        out.tray.push(Slot { x: tray_right, w });
    }
    if !all_fit || input.has_hidden_tray {
        let ox = tray_right - overflow_w;
        if ox >= menus_end {
            out.overflow = Some(Slot {
                x: ox,
                w: overflow_w,
            });
        }
    }
    out
}

/// Text colour choice for the transparent menu bar (MB-03), with hysteresis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTone {
    /// Dark text, for bright wallpapers.
    Dark,
    /// Light text, for dark wallpapers.
    Light,
}

/// Choose dark text above 0.60 luminance and light text below 0.40; in between keep `prev`.
pub fn text_tone(luminance: f32, prev: TextTone) -> TextTone {
    if luminance > 0.60 {
        TextTone::Dark
    } else if luminance < 0.40 {
        TextTone::Light
    } else {
        prev
    }
}

/// Relative luminance of an sRGB colour (0–255 channels), per WCAG 2.x.
pub fn relative_luminance(r: u8, g: u8, b: u8) -> f32 {
    fn lin(c: u8) -> f32 {
        let c = c as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// What a click on a menu title should do (MB-16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleAction {
    Open(usize),
    /// The click only closed the menu that it dismissed; do not reopen.
    Nothing,
}

/// Window within which a click on the title whose menu was just closed by that same click does
/// not reopen it (MB-16).
pub const RECLICK_SUPPRESS_MS: u64 = 400;

/// Tracks the open menu for click and hover-switch behaviour (MB-16).
#[derive(Debug, Default)]
pub struct MenuTracker {
    open: Option<usize>,
    closed: Option<(usize, u64)>,
}

impl MenuTracker {
    pub fn open_index(&self) -> Option<usize> {
        self.open
    }

    pub fn on_opened(&mut self, i: usize) {
        self.open = Some(i);
    }

    /// The menu closed (Esc, outside click, command chosen, or switched away).
    pub fn on_closed(&mut self, now_ms: u64) {
        if let Some(i) = self.open.take() {
            self.closed = Some((i, now_ms));
        }
    }

    pub fn on_click(&mut self, i: usize, now_ms: u64) -> TitleAction {
        if let Some((c, t)) = self.closed {
            if c == i && now_ms.saturating_sub(t) <= RECLICK_SUPPRESS_MS {
                self.closed = None;
                return TitleAction::Nothing;
            }
        }
        TitleAction::Open(i)
    }

    /// Pointer moved over title `i` while a menu is open: switch without a click.
    pub fn on_hover(&self, i: usize) -> Option<usize> {
        match self.open {
            Some(o) if o != i => Some(i),
            _ => None,
        }
    }
}

/// Content signature: redraw only when it changes (MB-41).
#[derive(Debug, Clone, PartialEq, Eq, Default, Hash)]
pub struct Signature {
    pub app_name: String,
    pub titles: Vec<String>,
    pub clock: String,
    pub dark: bool,
    pub status: Vec<String>,
    pub tray: Vec<(String, bool)>,
    pub size: (i32, i32),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(width: i32) -> LayoutInput {
        LayoutInput {
            bar_width: width,
            dpi: 96,
            app_name_text: 50,
            title_texts: vec![30, 30, 40, 40, 30],
            status_contents: vec![80, 18, 18],
            tray_icons: vec![],
            has_hidden_tray: false,
        }
    }

    // MB-02a geometry.
    #[test]
    fn left_side_positions() {
        let l = layout(&input(1920), &LayoutMetrics::default());
        assert_eq!(l.logo, Some(Slot { x: 8, w: 34 }));
        assert_eq!(l.app_name, Some(Slot { x: 42, w: 70 }));
        assert_eq!(l.titles.len(), 5);
        assert_eq!(l.titles[0], Slot { x: 112, w: 50 });
        // Clock is rightmost: 1920 - 10 - (80 + 18).
        assert_eq!(l.status[0], Slot { x: 1812, w: 98 });
    }

    // MB-02b: narrow bar drops titles from the right, status items stay.
    #[test]
    fn narrow_bar_drops_titles() {
        let l = layout(&input(400), &LayoutMetrics::default());
        assert_eq!(l.status.len(), 3);
        assert!(l.titles.len() < 5);
        let last = l.titles.last().copied().unwrap_or(l.app_name.unwrap());
        assert!(last.x + last.w <= l.status.last().unwrap().x - 8);
    }

    // MB-24b: many tray icons → overflow button, no overlap with menus.
    #[test]
    fn tray_overflow() {
        let mut i = input(1000);
        i.tray_icons = vec![16; 30];
        let l = layout(&i, &LayoutMetrics::default());
        assert!(l.tray.len() < 30);
        let ov = l.overflow.expect("overflow shown");
        let menus_end = l.titles.last().map(|s| s.x + s.w).unwrap();
        assert!(ov.x >= menus_end);
        let leftmost_tray = l.tray.last().unwrap().x;
        assert!(leftmost_tray - ov.w >= menus_end + 60 - 1);
    }

    #[test]
    fn hidden_tray_shows_overflow_even_when_all_fit() {
        let mut i = input(1920);
        i.tray_icons = vec![16; 2];
        i.has_hidden_tray = true;
        let l = layout(&i, &LayoutMetrics::default());
        assert_eq!(l.tray.len(), 2);
        assert!(l.overflow.is_some());
        i.has_hidden_tray = false;
        assert!(layout(&i, &LayoutMetrics::default()).overflow.is_none());
    }

    #[test]
    fn hidpi_scales() {
        let mut i = input(2880);
        i.dpi = 144;
        let l = layout(&i, &LayoutMetrics::default());
        assert_eq!(l.logo, Some(Slot { x: 12, w: 51 }));
    }

    // MB-03a hysteresis.
    #[test]
    fn tone_hysteresis() {
        assert_eq!(text_tone(0.9, TextTone::Light), TextTone::Dark);
        assert_eq!(text_tone(0.1, TextTone::Dark), TextTone::Light);
        assert_eq!(text_tone(0.5, TextTone::Dark), TextTone::Dark);
        assert_eq!(text_tone(0.5, TextTone::Light), TextTone::Light);
        assert!(relative_luminance(255, 255, 255) > 0.99);
        assert!(relative_luminance(0, 0, 0) < 0.01);
    }

    // MB-16a / MB-16b.
    #[test]
    fn click_and_hover() {
        let mut t = MenuTracker::default();
        assert_eq!(t.on_click(0, 0), TitleAction::Open(0));
        t.on_opened(0);
        assert_eq!(t.on_hover(1), Some(1));
        assert_eq!(t.on_hover(0), None);
        // Clicking "File" again: the click closes the menu first, then arrives here.
        t.on_closed(1000);
        assert_eq!(t.on_click(0, 1100), TitleAction::Nothing);
        assert_eq!(t.on_click(0, 1200), TitleAction::Open(0));
        t.on_opened(0);
        t.on_closed(2000);
        assert_eq!(t.on_click(0, 2500), TitleAction::Open(0));
    }
}

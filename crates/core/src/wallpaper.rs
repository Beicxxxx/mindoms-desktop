//! Text colour over a transparent menu bar (MB-03): which part of the wallpaper image lies
//! under the bar, its average brightness, and the dark/light choice with hysteresis.

/// How Windows places the wallpaper (`DESKTOP_WALLPAPER_POSITION`, same numbering).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Center = 0,
    Tile = 1,
    Stretch = 2,
    Fit = 3,
    Fill = 4,
    Span = 5,
}

impl Position {
    pub fn from_raw(v: i32) -> Self {
        match v {
            0 => Self::Center,
            1 => Self::Tile,
            2 => Self::Stretch,
            3 => Self::Fit,
            5 => Self::Span,
            _ => Self::Fill,
        }
    }
}

/// A rectangle in image pixels: x, y, width, height.
pub type Strip = (u32, u32, u32, u32);

/// The part of an `img_w`×`img_h` image shown under the top `strip_h` pixels of an
/// `mon_w`×`mon_h` monitor. `None` when only the background colour shows there (an image
/// that is fitted or centred with a band above it). Span is treated as Fill on the primary
/// monitor.
pub fn strip_under_bar(
    (img_w, img_h): (u32, u32),
    (mon_w, mon_h): (u32, u32),
    strip_h: u32,
    pos: Position,
) -> Option<Strip> {
    if img_w == 0 || img_h == 0 || mon_w == 0 || mon_h == 0 || strip_h == 0 {
        return None;
    }
    let (iw, ih, mw, mh, sh) = (
        img_w as f64,
        img_h as f64,
        mon_w as f64,
        mon_h as f64,
        strip_h as f64,
    );
    let clamp = |x: f64, y: f64, w: f64, h: f64| -> Option<Strip> {
        let x0 = x.max(0.0).floor();
        let y0 = y.max(0.0).floor();
        let x1 = (x + w).min(iw).ceil();
        let y1 = (y + h).min(ih).ceil();
        (x1 > x0 && y1 > y0).then_some((x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32))
    };
    match pos {
        Position::Stretch => clamp(0.0, 0.0, iw, sh * ih / mh),
        Position::Fill | Position::Span => {
            let s = (mw / iw).max(mh / ih);
            let ox = (mw - iw * s) / 2.0;
            let oy = (mh - ih * s) / 2.0;
            clamp(-ox / s, -oy / s, mw / s, sh / s)
        }
        Position::Fit => {
            let s = (mw / iw).min(mh / ih);
            let oy = (mh - ih * s) / 2.0;
            if oy >= sh {
                return None;
            }
            clamp(0.0, 0.0, iw, (sh - oy) / s)
        }
        Position::Center => {
            let ox = (mw - iw) / 2.0;
            let oy = (mh - ih) / 2.0;
            if oy >= sh {
                return None;
            }
            clamp(-ox, -oy, mw, sh - oy.max(0.0))
        }
        Position::Tile => clamp(0.0, 0.0, mw, sh),
    }
}

/// Brightness of one sRGB colour, 0–1 (Rec. 709 weights on the encoded values, which track
/// perceived lightness better than linear light for a threshold like this).
pub fn brightness(r: u8, g: u8, b: u8) -> f32 {
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0
}

/// Average brightness of 32-bit BGRA pixels, rows of `stride` bytes. Samples at most about
/// 4,000 pixels evenly, which is plenty for an average.
pub fn average_brightness(bgra: &[u8], width: u32, height: u32, stride: usize) -> Option<f32> {
    if width == 0 || height == 0 {
        return None;
    }
    let total = width as usize * height as usize;
    let step = (total / 4000).max(1);
    let (mut sum, mut n) = (0.0f64, 0usize);
    let mut i = 0;
    while i < total {
        let (x, y) = (i % width as usize, i / width as usize);
        let o = y * stride + x * 4;
        if let Some(p) = bgra.get(o..o + 3) {
            sum += brightness(p[2], p[1], p[0]) as f64;
            n += 1;
        }
        i += step;
    }
    (n > 0).then(|| (sum / n as f64) as f32)
}

/// MB-03: dark text above 0.60, light text below 0.40, otherwise keep the last choice
/// (light text when there is none yet, as on a dark bar).
pub fn dark_text(brightness: f32, previous: Option<bool>) -> bool {
    if brightness > 0.60 {
        true
    } else if brightness < 0.40 {
        false
    } else {
        previous.unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hysteresis() {
        assert!(dark_text(1.0, None));
        assert!(!dark_text(0.0, Some(true)));
        assert!(dark_text(0.5, Some(true)));
        assert!(!dark_text(0.5, Some(false)));
        assert!(!dark_text(0.5, None));
    }

    #[test]
    fn brightness_of_pixels() {
        let white = [255u8; 16];
        assert!((average_brightness(&white, 2, 2, 8).unwrap() - 1.0).abs() < 1e-4);
        let black = [0, 0, 0, 255, 0, 0, 0, 255];
        assert_eq!(average_brightness(&black, 2, 1, 8), Some(0.0));
        // Pure green is brighter than pure blue.
        assert!(brightness(0, 255, 0) > brightness(0, 0, 255));
        assert_eq!(average_brightness(&[], 0, 0, 0), None);
    }

    #[test]
    fn fill_crops_the_middle() {
        // 4000×1000 image on a 1920×1080 monitor: scaled to fit height, sides cropped.
        let s = strip_under_bar((4000, 1000), (1920, 1080), 54, Position::Fill).unwrap();
        assert_eq!(s.1, 0);
        assert!(s.0 > 1000 && s.0 < 1200, "{s:?}");
        assert!(s.3 == 50 || s.3 == 51, "{s:?}");
        // Tall image: scaled to width, top cropped.
        let s = strip_under_bar((1000, 4000), (1920, 1080), 54, Position::Fill).unwrap();
        assert_eq!(s.0, 0);
        assert!(s.1 > 1600, "{s:?}");
    }

    #[test]
    fn fit_and_centre_can_show_only_the_background() {
        // Wide image fitted: a band of background colour above it.
        assert_eq!(
            strip_under_bar((4000, 1000), (1920, 1080), 54, Position::Fit),
            None
        );
        // Small image centred: background colour at the top.
        assert_eq!(
            strip_under_bar((800, 600), (1920, 1080), 54, Position::Center),
            None
        );
        // Large image centred: its middle shows.
        let s = strip_under_bar((3840, 2160), (1920, 1080), 54, Position::Center).unwrap();
        assert_eq!(s, (960, 540, 1920, 54));
    }

    #[test]
    fn stretch_and_tile() {
        assert_eq!(
            strip_under_bar((1000, 500), (2000, 1000), 50, Position::Stretch),
            Some((0, 0, 1000, 25))
        );
        assert_eq!(
            strip_under_bar((100, 100), (2000, 1000), 50, Position::Tile),
            Some((0, 0, 100, 50))
        );
        assert_eq!(Position::from_raw(9), Position::Fill);
    }
}

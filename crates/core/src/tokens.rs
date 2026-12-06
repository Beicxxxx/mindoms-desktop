//! Design tokens (M1 plan §4.2).
//!
//! Every visual constant the UI uses comes from here, and every token records where its value
//! comes from. The user has no Mac, so values come from public sources, in this priority:
//! 1. Apple Human Interface Guidelines text (`Status::Documented`).
//! 2. Pixel measurements of Apple's official screenshots (`Status::Measured`).
//! 3. Reputable reviews / community measurements, or Mindoms behaviour specs (`Status::Secondary`).
//! 4. Values not yet backed by a source (`Status::Estimated`): they must be measured before M1
//!    acceptance (see `docs/design-tokens.zh.md`).
//!
//! Apple's Figma/Sketch kits are never used: their licence forbids use for non-Apple software.

/// How well a value is backed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Documented,
    Measured,
    Secondary,
    Estimated,
}

/// One token with its provenance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Token {
    pub name: &'static str,
    pub value: f32,
    pub unit: &'static str,
    pub status: Status,
    pub source: &'static str,
}

const HIG_MENU_BAR: &str = "Apple HIG, The menu bar: \"The menu bar's height is 24 pt.\" https://developer.apple.com/design/human-interface-guidelines/the-menu-bar";
const HIG_TYPE: &str = "Apple HIG, Typography, macOS built-in text styles table https://developer.apple.com/design/human-interface-guidelines/typography";
const HIG_MATERIALS: &str = "Apple HIG, Materials: clear Liquid Glass over bright content, dark dimming layer of 35% opacity https://developer.apple.com/design/human-interface-guidelines/materials";
const SPEC_04: &str = "Mindoms spec docs/specs/04-menubar.md (MB-02)";
const SPEC_05: &str = "Mindoms spec docs/specs/05-dock.md";
const COMMUNITY_DOCK: &str = "Community measurement of macOS 27 Dock screenshots, GNOMAC issue #10 https://github.com/Nayzer974/GNOMAC/issues/10 (secondary; verify against apple.com screenshots)";
const WINDOW_RADIUS: &str = "Reports differ: 16 pt (github.com/hinrichb/corners README) vs 20 pt (gamery.app/blog/liquid-glass); measure on official screenshots";
const ICON_GRID: &str = "macOS app icon body 824×824 centred on a 1024×1024 canvas (100 px gutter), Apple Developer Forums thread 670578 https://developer.apple.com/forums/thread/670578. Windows icons fill their square, so the Dock draws them at 824/1024 of the slot to match the visual density of macOS icons";
const NONE_YET_MOTION: &str = "No public source; screenshots cannot show timing. Measure frame by frame from an official macOS 27 demo video";
const NONE_YET: &str = "No public source found yet; measure from official macOS 27 screenshots (apple.com newsroom / WWDC26) before acceptance";

macro_rules! token {
    ($const:ident, $name:literal, $value:expr, $unit:literal, $status:ident, $source:expr) => {
        pub const $const: Token = Token {
            name: $name,
            value: $value,
            unit: $unit,
            status: Status::$status,
            source: $source,
        };
    };
}

// Menu bar.
token!(
    MENU_BAR_HEIGHT,
    "menubar.height",
    24.0,
    "pt",
    Documented,
    HIG_MENU_BAR
);
token!(
    MENU_BAR_FONT_SIZE,
    "menubar.font_size",
    13.0,
    "pt",
    Documented,
    HIG_TYPE
);
token!(
    MENU_BAR_LEFT_MARGIN,
    "menubar.left_margin",
    8.0,
    "pt",
    Secondary,
    SPEC_04
);
token!(
    MENU_BAR_LOGO_WIDTH,
    "menubar.logo_width",
    34.0,
    "pt",
    Secondary,
    SPEC_04
);
token!(
    MENU_BAR_TITLE_PADDING,
    "menubar.title_padding",
    20.0,
    "pt",
    Secondary,
    SPEC_04
);
token!(
    MENU_BAR_RIGHT_MARGIN,
    "menubar.right_margin",
    10.0,
    "pt",
    Secondary,
    SPEC_04
);
token!(
    MENU_BAR_STATUS_PADDING,
    "menubar.status_item_padding",
    9.0,
    "pt",
    Secondary,
    SPEC_04
);
token!(
    MENU_BAR_STATUS_ICON,
    "menubar.status_icon_size",
    16.0,
    "pt",
    Estimated,
    NONE_YET
);
token!(
    MENU_BAR_HIGHLIGHT_RADIUS,
    "menubar.title_highlight_radius",
    5.0,
    "pt",
    Estimated,
    NONE_YET
);

// Text styles (macOS built-in styles).
token!(
    TEXT_BODY_SIZE,
    "text.body.size",
    13.0,
    "pt",
    Documented,
    HIG_TYPE
);
token!(
    TEXT_BODY_LINE,
    "text.body.line_height",
    16.0,
    "pt",
    Documented,
    HIG_TYPE
);
token!(
    TEXT_CALLOUT_SIZE,
    "text.callout.size",
    12.0,
    "pt",
    Documented,
    HIG_TYPE
);
token!(
    TEXT_SUBHEADLINE_SIZE,
    "text.subheadline.size",
    11.0,
    "pt",
    Documented,
    HIG_TYPE
);
token!(
    TEXT_MIN_SIZE,
    "text.minimum.size",
    10.0,
    "pt",
    Documented,
    HIG_TYPE
);

// Menus.
token!(
    MENU_ITEM_HEIGHT,
    "menu.item_height",
    22.0,
    "pt",
    Estimated,
    NONE_YET
);
token!(
    MENU_CORNER_RADIUS,
    "menu.corner_radius",
    12.0,
    "pt",
    Estimated,
    NONE_YET
);
token!(MENU_PADDING, "menu.padding", 5.0, "pt", Estimated, NONE_YET);
token!(
    MENU_SELECTION_RADIUS,
    "menu.selection_radius",
    6.0,
    "pt",
    Estimated,
    NONE_YET
);
token!(
    WINDOW_CORNER_RADIUS,
    "window.corner_radius",
    16.0,
    "pt",
    Estimated,
    WINDOW_RADIUS
);

// Dock.
token!(
    DOCK_ICON_SIZE,
    "dock.icon_size",
    48.0,
    "pt",
    Secondary,
    SPEC_05
);
token!(
    DOCK_MAGNIFIED_SIZE,
    "dock.magnified_size",
    128.0,
    "pt",
    Secondary,
    SPEC_05
);
token!(
    DOCK_PADDING_RATIO,
    "dock.padding_ratio",
    0.175,
    "× icon",
    Secondary,
    COMMUNITY_DOCK
);
token!(
    DOCK_CORNER_RATIO,
    "dock.corner_ratio",
    0.39,
    "× dock thickness",
    Secondary,
    COMMUNITY_DOCK
);
token!(
    DOCK_SEPARATOR_RATIO,
    "dock.separator_ratio",
    0.36,
    "× icon",
    Estimated,
    NONE_YET
);
token!(
    DOCK_INDICATOR_SIZE,
    "dock.indicator_size",
    4.0,
    "pt",
    Secondary,
    COMMUNITY_DOCK
);
token!(
    DOCK_INDICATOR_OFFSET,
    "dock.indicator_offset",
    3.0,
    "pt",
    Secondary,
    COMMUNITY_DOCK
);
token!(
    DOCK_INDICATOR_OPACITY,
    "dock.indicator_opacity",
    0.55,
    "",
    Secondary,
    COMMUNITY_DOCK
);
token!(
    DOCK_MAGNIFY_RADIUS,
    "dock.magnify_radius",
    3.0,
    "slots",
    Secondary,
    SPEC_05
);
token!(
    DOCK_LABEL_MAX_WIDTH,
    "dock.label_max_width",
    250.0,
    "pt",
    Secondary,
    SPEC_05
);
token!(
    DOCK_ICON_CONTENT_RATIO,
    "dock.icon_content_ratio",
    0.805,
    "× slot",
    Secondary,
    ICON_GRID
);
token!(
    DOCK_MENU_GAP,
    "dock.menu_gap",
    8.0,
    "pt",
    Secondary,
    SPEC_05
);

// Material (Liquid Glass approximation; no refraction in M1).
token!(GLASS_OPACITY_DEFAULT, "glass.opacity_default", 0.5, "0–1", Secondary, "9to5Mac, macOS 27 Golden Gate: Liquid Glass slider from transparent to opaque; M1 plan §4.1 puts the default in the middle https://9to5mac.com/2026/09/14/macos-27-golden-gate-now-available-here-is-everything-new/");
token!(
    GLASS_CLEAR_DIMMING,
    "glass.clear_dimming",
    0.35,
    "opacity",
    Documented,
    HIG_MATERIALS
);
token!(
    GLASS_BLUR_STD_DEV,
    "glass.blur_std_dev",
    30.0,
    "px",
    Estimated,
    NONE_YET
);
token!(
    GLASS_SATURATION,
    "glass.saturation",
    1.8,
    "×",
    Estimated,
    NONE_YET
);
token!(
    GLASS_TINT_LIGHT,
    "glass.tint_light_alpha",
    0.25,
    "opacity",
    Estimated,
    NONE_YET
);
token!(
    GLASS_TINT_DARK,
    "glass.tint_dark_alpha",
    0.35,
    "opacity",
    Estimated,
    NONE_YET
);
token!(
    GLASS_HIGHLIGHT_ALPHA,
    "glass.edge_highlight_alpha",
    0.35,
    "opacity",
    Estimated,
    NONE_YET
);

// Motion.
token!(
    MOTION_DOCK_HIDE,
    "motion.dock_autohide",
    320.0,
    "ms",
    Secondary,
    SPEC_05
);
token!(
    MOTION_DOCK_MAGNIFY,
    "motion.dock_magnify_settle",
    150.0,
    "ms",
    Secondary,
    SPEC_05
);
token!(
    MOTION_DOCK_BOUNCE_HOP,
    "motion.dock_bounce_hop",
    620.0,
    "ms",
    Secondary,
    SPEC_05
);
token!(
    MOTION_DOCK_ITEM,
    "motion.dock_item_in_out",
    300.0,
    "ms",
    Secondary,
    SPEC_05
);
token!(
    MOTION_DOCK_POOF,
    "motion.dock_poof",
    400.0,
    "ms",
    Estimated,
    NONE_YET_MOTION
);
token!(
    MOTION_MENU_FADE_OUT,
    "motion.menu_fade_out",
    150.0,
    "ms",
    Estimated,
    NONE_YET
);

/// Every token, for documentation and checks.
pub const ALL: &[Token] = &[
    MENU_BAR_HEIGHT,
    MENU_BAR_FONT_SIZE,
    MENU_BAR_LEFT_MARGIN,
    MENU_BAR_LOGO_WIDTH,
    MENU_BAR_TITLE_PADDING,
    MENU_BAR_RIGHT_MARGIN,
    MENU_BAR_STATUS_PADDING,
    MENU_BAR_STATUS_ICON,
    MENU_BAR_HIGHLIGHT_RADIUS,
    TEXT_BODY_SIZE,
    TEXT_BODY_LINE,
    TEXT_CALLOUT_SIZE,
    TEXT_SUBHEADLINE_SIZE,
    TEXT_MIN_SIZE,
    MENU_ITEM_HEIGHT,
    MENU_CORNER_RADIUS,
    MENU_PADDING,
    MENU_SELECTION_RADIUS,
    WINDOW_CORNER_RADIUS,
    DOCK_ICON_SIZE,
    DOCK_MAGNIFIED_SIZE,
    DOCK_PADDING_RATIO,
    DOCK_CORNER_RATIO,
    DOCK_SEPARATOR_RATIO,
    DOCK_INDICATOR_SIZE,
    DOCK_INDICATOR_OFFSET,
    DOCK_INDICATOR_OPACITY,
    DOCK_MAGNIFY_RADIUS,
    DOCK_LABEL_MAX_WIDTH,
    DOCK_ICON_CONTENT_RATIO,
    DOCK_MENU_GAP,
    GLASS_OPACITY_DEFAULT,
    GLASS_CLEAR_DIMMING,
    GLASS_BLUR_STD_DEV,
    GLASS_SATURATION,
    GLASS_TINT_LIGHT,
    GLASS_TINT_DARK,
    GLASS_HIGHLIGHT_ALPHA,
    MOTION_DOCK_HIDE,
    MOTION_DOCK_MAGNIFY,
    MOTION_DOCK_BOUNCE_HOP,
    MOTION_DOCK_ITEM,
    MOTION_DOCK_POOF,
    MOTION_MENU_FADE_OUT,
];

/// An sRGB colour, 0–255 per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// A colour pair for light and dark appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dynamic {
    pub light: Rgb,
    pub dark: Rgb,
}

/// System accent colours, default contrast. Source: Apple HIG, Color, Specifications — System
/// colors table (https://developer.apple.com/design/human-interface-guidelines/color).
pub mod color {
    use super::{Dynamic, Rgb};
    pub const RED: Dynamic = Dynamic {
        light: Rgb(255, 56, 60),
        dark: Rgb(255, 66, 69),
    };
    pub const ORANGE: Dynamic = Dynamic {
        light: Rgb(255, 141, 40),
        dark: Rgb(255, 146, 48),
    };
    pub const YELLOW: Dynamic = Dynamic {
        light: Rgb(255, 204, 0),
        dark: Rgb(255, 214, 0),
    };
    pub const GREEN: Dynamic = Dynamic {
        light: Rgb(52, 199, 89),
        dark: Rgb(48, 209, 88),
    };
    pub const MINT: Dynamic = Dynamic {
        light: Rgb(0, 200, 179),
        dark: Rgb(0, 218, 195),
    };
    pub const TEAL: Dynamic = Dynamic {
        light: Rgb(0, 195, 208),
        dark: Rgb(0, 210, 224),
    };
    pub const CYAN: Dynamic = Dynamic {
        light: Rgb(0, 192, 232),
        dark: Rgb(60, 211, 254),
    };
    pub const BLUE: Dynamic = Dynamic {
        light: Rgb(0, 136, 255),
        dark: Rgb(0, 145, 255),
    };
    pub const INDIGO: Dynamic = Dynamic {
        light: Rgb(97, 85, 245),
        dark: Rgb(109, 124, 255),
    };
    pub const PURPLE: Dynamic = Dynamic {
        light: Rgb(203, 48, 224),
        dark: Rgb(219, 52, 242),
    };
    pub const PINK: Dynamic = Dynamic {
        light: Rgb(255, 45, 85),
        dark: Rgb(255, 55, 95),
    };
    pub const BROWN: Dynamic = Dynamic {
        light: Rgb(172, 127, 94),
        dark: Rgb(183, 138, 102),
    };

    /// Primary label colour on glass: near-black / near-white. Estimated (HIG gives no values
    /// for macOS label colours); measure from screenshots.
    pub const LABEL: Dynamic = Dynamic {
        light: Rgb(0, 0, 0),
        dark: Rgb(255, 255, 255),
    };
}

/// Look up a token by name.
pub fn get(name: &str) -> Option<&'static Token> {
    ALL.iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_has_a_source_and_unique_name() {
        let mut names: Vec<&str> = ALL.iter().map(|t| t.name).collect();
        names.sort_unstable();
        let n = names.len();
        names.dedup();
        assert_eq!(names.len(), n, "duplicate token names");
        for t in ALL {
            assert!(!t.source.trim().is_empty(), "{} has no source", t.name);
            assert!(t.value.is_finite());
        }
    }

    // docs/design-tokens.zh.md must list every token.
    #[test]
    fn every_token_is_documented() {
        let doc = include_str!("../../../docs/design-tokens.zh.md");
        for t in ALL {
            assert!(
                doc.contains(&format!("`{}`", t.name)),
                "{} is missing from docs/design-tokens.zh.md",
                t.name
            );
        }
    }

    #[test]
    fn documented_values() {
        assert_eq!(get("menubar.height").unwrap().value, 24.0);
        assert_eq!(get("menubar.height").unwrap().status, Status::Documented);
        assert_eq!(color::BLUE.light, Rgb(0, 136, 255));
    }

    #[test]
    fn dock_metrics_match_tokens() {
        let m = crate::dock::layout::DockMetrics::default();
        assert_eq!(m.padding_ratio, DOCK_PADDING_RATIO.value);
        assert_eq!(m.separator_ratio, DOCK_SEPARATOR_RATIO.value);
    }
}

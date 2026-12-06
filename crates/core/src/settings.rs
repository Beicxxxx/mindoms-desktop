//! User settings (COM-10, DK-60).
//!
//! Settings live in `settings.toml` (UTF-8) in Mindoms's folder under the user's roaming profile.
//! Loading is lenient: a damaged file or a single bad value never stops the shell. Each bad value
//! falls back to its default, every other value is kept, and a warning is returned for the log.
//! Numeric values are clamped to their documented range.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use toml::{Table, Value};

/// File name of the settings file inside the Mindoms data folder.
pub const FILE_NAME: &str = "settings.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en-US")]
    EnUs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    /// Follow the Windows light/dark setting.
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct General {
    pub language: Language,
    pub appearance: Appearance,
    /// Liquid-Glass-style opacity slider: 0 = most transparent, 1 = most opaque.
    /// macOS 27 puts the default in the middle (M1 plan §4.1).
    pub glass_opacity: f32,
    /// Primary interface font family (M1 plan §3: "界面字体").
    pub ui_font: String,
    /// Add "disable occlusion detection" to Chromium and Electron apps started by Mindoms (APP-24).
    pub chromium_no_occlusion: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            language: Language::Auto,
            appearance: Appearance::Auto,
            glass_opacity: 0.5,
            ui_font: "Inter".to_owned(),
            chromium_no_occlusion: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MenuBarBackground {
    #[default]
    Glass,
    /// Fully transparent; text colour follows the wallpaper (MB-03).
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockStyle {
    /// Weekday, date and time.
    #[default]
    Full,
    TimeOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HourCycle {
    /// Follow the Windows regional setting.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "12")]
    H12,
    #[serde(rename = "24")]
    H24,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuBar {
    pub background: MenuBarBackground,
    pub clock_style: ClockStyle,
    pub hour_cycle: HourCycle,
    pub show_seconds: bool,
    pub show_wifi: bool,
    pub show_battery: bool,
    pub show_input_method: bool,
    pub show_sound: bool,
    pub show_bluetooth: bool,
}

impl Default for MenuBar {
    fn default() -> Self {
        Self {
            background: MenuBarBackground::Glass,
            clock_style: ClockStyle::Full,
            hour_cycle: HourCycle::Auto,
            show_seconds: false,
            show_wifi: true,
            show_battery: true,
            show_input_method: true,
            show_sound: false,
            show_bluetooth: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DockPosition {
    #[default]
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AutoHide {
    #[default]
    Off,
    Always,
    /// Hide only while the foreground app's window touches the Dock (DK-63).
    Smart,
    /// Never show the Dock and reserve no space.
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DockColor {
    #[default]
    Auto,
    Light,
    Dark,
    Accent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IndicatorStyle {
    #[default]
    Dot,
    Dash,
}

/// Dock settings (DK-60). Ranges are enforced by [`Settings::clamp`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dock {
    pub position: DockPosition,
    pub autohide: AutoHide,
    /// 16–128 pt.
    pub icon_size: f32,
    pub magnification: bool,
    /// icon_size–256 pt.
    pub magnified_size: f32,
    /// Extra spacing between items, 0–48 pt.
    pub spacing: f32,
    /// Distance from the screen edge, 0–80 pt. `None` = 10 % of the icon size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge_offset: Option<f32>,
    /// Background corner radius as a fraction of the Dock thickness: 0 = square, 1 = capsule.
    /// `None` = design-token default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f32>,
    pub background_color: DockColor,
    /// 0 = blur only, 1 = solid. `None` = follow the glass slider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_opacity: Option<f32>,
    pub labels: bool,
    pub indicator_style: IndicatorStyle,
    pub indicator_large: bool,
    pub separator: bool,
    pub launcher: bool,
    pub downloads: bool,
    /// Clicking the icon of the app already in front hides it (DK-21; default off).
    pub click_to_hide: bool,
    pub launch_bounce: bool,
    pub notify_bounce: bool,
    /// Device name of the monitor the Dock lives on; `None` = primary monitor (DK-03).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    /// Gap between maximized windows and the Dock, 0–32 pt (DK-61).
    pub maximized_gap: f32,
    /// Minimize windows into their app icon instead of a thumbnail slot (DK-50).
    pub minimize_to_app: bool,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            position: DockPosition::Bottom,
            autohide: AutoHide::Off,
            icon_size: 48.0,
            magnification: false,
            magnified_size: 128.0,
            spacing: 0.0,
            edge_offset: None,
            corner_radius: None,
            background_color: DockColor::Auto,
            background_opacity: None,
            labels: true,
            indicator_style: IndicatorStyle::Dot,
            indicator_large: false,
            separator: true,
            launcher: true,
            downloads: true,
            click_to_hide: false,
            launch_bounce: true,
            notify_bounce: true,
            monitor: None,
            maximized_gap: 4.0,
            minimize_to_app: false,
        }
    }
}

impl Dock {
    /// Effective distance from the screen edge in pt.
    pub fn effective_edge_offset(&self) -> f32 {
        self.edge_offset.unwrap_or(self.icon_size * 0.1)
    }
}

/// Whether one tray icon is shown in the menu bar. Keyed by executable path plus icon identity,
/// never by tooltip text (TRY-33).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayPref {
    /// Lower-cased full path of the owning executable.
    pub exe: String,
    /// GUID string, or `uid:<n>` for icons identified by window and number.
    pub id: String,
    pub in_menu_bar: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Tray {
    #[serde(default)]
    pub icons: Vec<TrayPref>,
}

impl Tray {
    /// Whether an icon shows in the menu bar. Unknown icons are shown (MB-24 default).
    pub fn in_menu_bar(&self, exe: &str, id: &str) -> bool {
        self.icons
            .iter()
            .find(|p| p.exe.eq_ignore_ascii_case(exe) && p.id == id)
            .is_none_or(|p| p.in_menu_bar)
    }

    pub fn set_in_menu_bar(&mut self, exe: &str, id: &str, show: bool) {
        let exe = exe.to_lowercase();
        match self.icons.iter_mut().find(|p| p.exe == exe && p.id == id) {
            Some(p) => p.in_menu_bar = show,
            None => self.icons.push(TrayPref {
                exe,
                id: id.to_owned(),
                in_menu_bar: show,
            }),
        }
    }
}

/// All user settings.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Settings {
    pub general: General,
    pub menubar: MenuBar,
    pub dock: Dock,
    pub tray: Tray,
}

/// A problem found while loading settings. Goes to the log (COM-10b).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning(pub String);

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn read<T: DeserializeOwned>(
    root: &Table,
    section: &str,
    key: &str,
    out: &mut T,
    warnings: &mut Vec<Warning>,
) {
    let Some(v) = root
        .get(section)
        .and_then(Value::as_table)
        .and_then(|t| t.get(key))
    else {
        return;
    };
    match v.clone().try_into::<T>() {
        Ok(x) => *out = x,
        Err(e) => warnings.push(Warning(format!(
            "settings: [{section}] {key} = {v} is invalid ({}); using the default",
            e.to_string().trim()
        ))),
    }
}

fn read_opt<T: DeserializeOwned>(
    root: &Table,
    section: &str,
    key: &str,
    out: &mut Option<T>,
    warnings: &mut Vec<Warning>,
) {
    if let Some(v) = root
        .get(section)
        .and_then(Value::as_table)
        .and_then(|t| t.get(key))
    {
        match v.clone().try_into::<T>() {
            Ok(x) => *out = Some(x),
            Err(e) => warnings.push(Warning(format!(
                "settings: [{section}] {key} = {v} is invalid ({}); using the default",
                e.to_string().trim()
            ))),
        }
    }
}

fn clamp_f32(v: &mut f32, lo: f32, hi: f32, name: &str, warnings: &mut Vec<Warning>) {
    let c = if v.is_nan() { lo } else { v.clamp(lo, hi) };
    if c != *v {
        warnings.push(Warning(format!(
            "settings: {name} = {v} is out of range {lo}–{hi}; using {c}"
        )));
        *v = c;
    }
}

impl Settings {
    /// Parse settings leniently. Never fails: problems become warnings.
    pub fn from_toml_str(text: &str) -> (Settings, Vec<Warning>) {
        let mut w = Vec::new();
        let mut s = Settings::default();
        let root: Table = match text.parse::<Table>() {
            Ok(t) => t,
            Err(e) => {
                w.push(Warning(format!(
                    "settings: file is not valid TOML ({}); using all defaults",
                    e.to_string().lines().next().unwrap_or("")
                )));
                return (s, w);
            }
        };

        let g = &mut s.general;
        read(&root, "general", "language", &mut g.language, &mut w);
        read(&root, "general", "appearance", &mut g.appearance, &mut w);
        read(
            &root,
            "general",
            "glass_opacity",
            &mut g.glass_opacity,
            &mut w,
        );
        read(&root, "general", "ui_font", &mut g.ui_font, &mut w);
        read(
            &root,
            "general",
            "chromium_no_occlusion",
            &mut g.chromium_no_occlusion,
            &mut w,
        );

        let m = &mut s.menubar;
        read(&root, "menubar", "background", &mut m.background, &mut w);
        read(&root, "menubar", "clock_style", &mut m.clock_style, &mut w);
        read(&root, "menubar", "hour_cycle", &mut m.hour_cycle, &mut w);
        read(
            &root,
            "menubar",
            "show_seconds",
            &mut m.show_seconds,
            &mut w,
        );
        read(&root, "menubar", "show_wifi", &mut m.show_wifi, &mut w);
        read(
            &root,
            "menubar",
            "show_battery",
            &mut m.show_battery,
            &mut w,
        );
        read(
            &root,
            "menubar",
            "show_input_method",
            &mut m.show_input_method,
            &mut w,
        );
        read(&root, "menubar", "show_sound", &mut m.show_sound, &mut w);
        read(
            &root,
            "menubar",
            "show_bluetooth",
            &mut m.show_bluetooth,
            &mut w,
        );

        let d = &mut s.dock;
        read(&root, "dock", "position", &mut d.position, &mut w);
        read(&root, "dock", "autohide", &mut d.autohide, &mut w);
        read(&root, "dock", "icon_size", &mut d.icon_size, &mut w);
        read(&root, "dock", "magnification", &mut d.magnification, &mut w);
        read(
            &root,
            "dock",
            "magnified_size",
            &mut d.magnified_size,
            &mut w,
        );
        read(&root, "dock", "spacing", &mut d.spacing, &mut w);
        read_opt(&root, "dock", "edge_offset", &mut d.edge_offset, &mut w);
        read_opt(&root, "dock", "corner_radius", &mut d.corner_radius, &mut w);
        read(
            &root,
            "dock",
            "background_color",
            &mut d.background_color,
            &mut w,
        );
        read_opt(
            &root,
            "dock",
            "background_opacity",
            &mut d.background_opacity,
            &mut w,
        );
        read(&root, "dock", "labels", &mut d.labels, &mut w);
        read(
            &root,
            "dock",
            "indicator_style",
            &mut d.indicator_style,
            &mut w,
        );
        read(
            &root,
            "dock",
            "indicator_large",
            &mut d.indicator_large,
            &mut w,
        );
        read(&root, "dock", "separator", &mut d.separator, &mut w);
        read(&root, "dock", "launcher", &mut d.launcher, &mut w);
        read(&root, "dock", "downloads", &mut d.downloads, &mut w);
        read(&root, "dock", "click_to_hide", &mut d.click_to_hide, &mut w);
        read(&root, "dock", "launch_bounce", &mut d.launch_bounce, &mut w);
        read(&root, "dock", "notify_bounce", &mut d.notify_bounce, &mut w);
        read_opt(&root, "dock", "monitor", &mut d.monitor, &mut w);
        read(&root, "dock", "maximized_gap", &mut d.maximized_gap, &mut w);
        read(
            &root,
            "dock",
            "minimize_to_app",
            &mut d.minimize_to_app,
            &mut w,
        );

        if let Some(icons) = root
            .get("tray")
            .and_then(Value::as_table)
            .and_then(|t| t.get("icons"))
            .and_then(Value::as_array)
        {
            for v in icons {
                match v.clone().try_into::<TrayPref>() {
                    Ok(p) => s.tray.icons.push(p),
                    Err(_) => w.push(Warning(format!(
                        "settings: [tray] icon entry {v} is invalid; skipped"
                    ))),
                }
            }
        }

        s.clamp(&mut w);
        (s, w)
    }

    /// Clamp every numeric value into its range (COM-10, DK-60b).
    pub fn clamp(&mut self, w: &mut Vec<Warning>) {
        clamp_f32(
            &mut self.general.glass_opacity,
            0.0,
            1.0,
            "general.glass_opacity",
            w,
        );
        let d = &mut self.dock;
        clamp_f32(&mut d.icon_size, 16.0, 128.0, "dock.icon_size", w);
        let lo = d.icon_size;
        clamp_f32(&mut d.magnified_size, lo, 256.0, "dock.magnified_size", w);
        clamp_f32(&mut d.spacing, 0.0, 48.0, "dock.spacing", w);
        clamp_f32(&mut d.maximized_gap, 0.0, 32.0, "dock.maximized_gap", w);
        if let Some(v) = d.edge_offset.as_mut() {
            clamp_f32(v, 0.0, 80.0, "dock.edge_offset", w);
        }
        if let Some(v) = d.corner_radius.as_mut() {
            clamp_f32(v, 0.0, 1.0, "dock.corner_radius", w);
        }
        if let Some(v) = d.background_opacity.as_mut() {
            clamp_f32(v, 0.0, 1.0, "dock.background_opacity", w);
        }
        if self.general.ui_font.trim().is_empty() {
            w.push(Warning(
                "settings: general.ui_font is empty; using Inter".into(),
            ));
            self.general.ui_font = "Inter".into();
        }
    }

    /// Serialize to TOML for writing.
    pub fn to_toml_string(&self) -> String {
        toml::to_string_pretty(self).expect("settings always serialize")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip() {
        let s = Settings::default();
        let text = s.to_toml_string();
        let (back, w) = Settings::from_toml_str(&text);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(back, s);
    }

    #[test]
    fn broken_file_gives_defaults_and_a_warning() {
        let (s, w) = Settings::from_toml_str("this is [not toml");
        assert_eq!(s, Settings::default());
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn one_bad_value_keeps_the_others() {
        let text = r#"
            [dock]
            icon_size = "abc"
            position = "left"
            [menubar]
            hour_cycle = "24"
        "#;
        let (s, w) = Settings::from_toml_str(text);
        assert_eq!(s.dock.icon_size, 48.0);
        assert_eq!(s.dock.position, DockPosition::Left);
        assert_eq!(s.menubar.hour_cycle, HourCycle::H24);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].0.contains("icon_size"));
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let text = r#"
            [dock]
            icon_size = 500
            magnified_size = 10
            spacing = -3
            edge_offset = 1000.0
            [general]
            glass_opacity = 2.0
        "#;
        let (s, w) = Settings::from_toml_str(text);
        assert_eq!(s.dock.icon_size, 128.0);
        assert_eq!(s.dock.magnified_size, 128.0); // not below icon size
        assert_eq!(s.dock.spacing, 0.0);
        assert_eq!(s.dock.edge_offset, Some(80.0));
        assert_eq!(s.general.glass_opacity, 1.0);
        assert_eq!(w.len(), 5, "{w:?}");
    }

    #[test]
    fn unknown_enum_value_falls_back() {
        let (s, w) = Settings::from_toml_str("[dock]\nposition = \"top\"\n");
        assert_eq!(s.dock.position, DockPosition::Bottom);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn integers_are_accepted_for_floats() {
        let (s, w) = Settings::from_toml_str("[dock]\nicon_size = 64\n");
        assert!(w.is_empty());
        assert_eq!(s.dock.icon_size, 64.0);
    }

    #[test]
    fn edge_offset_defaults_to_ten_percent() {
        let d = Dock::default();
        assert!((d.effective_edge_offset() - 4.8).abs() < 1e-6);
    }

    #[test]
    fn tray_prefs_are_keyed_by_exe_and_id() {
        let mut t = Tray::default();
        assert!(t.in_menu_bar(r"C:\x\a.exe", "uid:1"));
        t.set_in_menu_bar(r"C:\X\A.exe", "uid:1", false);
        assert!(!t.in_menu_bar(r"c:\x\a.exe", "uid:1"));
        assert!(t.in_menu_bar(r"c:\x\a.exe", "uid:2"));
        t.set_in_menu_bar(r"c:\x\a.exe", "uid:1", true);
        assert_eq!(t.icons.len(), 1);
    }
}

//! Right-side status items (MB-25 to MB-28) and the glyphs Mindoms draws for them. All glyphs
//! are drawn from simple shapes here: no Apple artwork or symbol fonts.

use mindoms_common::time::local_now;
use mindoms_core::clock::{self, ClockLocale, ClockOptions};
use mindoms_core::settings::Settings;
use mindoms_ui::paint::{self, Color, RectF};
use windows::core::Result;
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SSHORTTIME};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// The status items in right-to-left order (MB-02).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Clock(String),
    ControlCenter,
    Search,
    Input(String),
    Battery {
        percent: u8,
        charging: bool,
    },
    Wifi {
        bars: u8,
        connected: bool,
    },
    Sound {
        percent: u8,
        muted: bool,
        headphones: bool,
    },
    Bluetooth,
}

impl Status {
    /// Signature text for redraw decisions (MB-41).
    pub fn signature(&self) -> String {
        format!("{self:?}")
    }
}

/// Whether the regional short-time format is 24-hour.
pub fn system_uses_24h() -> bool {
    let mut buf = [0u16; 80];
    // SAFETY: valid buffer; null locale name = user default.
    let n = unsafe { GetLocaleInfoEx(None, LOCALE_SSHORTTIME, Some(&mut buf)) };
    if n <= 0 {
        return true;
    }
    clock::pattern_is_24h(&String::from_utf16_lossy(
        &buf[..(n as usize).saturating_sub(1)],
    ))
}

pub fn clock_options(s: &Settings) -> ClockOptions {
    ClockOptions {
        style: s.menubar.clock_style,
        hours: s.menubar.hour_cycle,
        seconds: s.menubar.show_seconds,
        system_uses_24h: system_uses_24h(),
    }
}

pub fn clock_text(loc: ClockLocale, o: &ClockOptions) -> String {
    clock::format(&local_now(), loc, o)
}

pub fn long_date(loc: ClockLocale) -> String {
    clock::long_date(&local_now(), loc)
}

/// Battery state, `None` on machines without a battery (MB-28).
pub fn battery() -> Option<(u8, bool)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: valid out struct.
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    // 128 = no system battery, 255 = unknown status.
    if s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 {
        return None;
    }
    Some((s.BatteryLifePercent, s.ACLineStatus == 1))
}

/// Short label of the foreground app's keyboard layout (MB-26): "A" for US English, otherwise
/// the region code of its locale.
pub fn input_label() -> String {
    // SAFETY: plain queries.
    let hkl = unsafe {
        let fg = GetForegroundWindow();
        let tid = GetWindowThreadProcessId(fg, None);
        GetKeyboardLayout(tid)
    };
    let langid = (hkl.0 as usize & 0xFFFF) as u32;
    if langid == 0x0409 {
        return "A".to_owned();
    }
    let mut buf = [0u16; 85];
    // SAFETY: valid buffer.
    let n = unsafe { LCIDToLocaleName(langid, Some(&mut buf), 0) };
    let name = String::from_utf16_lossy(&buf[..(n.max(1) as usize) - 1]);
    name.rsplit('-')
        .next()
        .filter(|r| r.len() == 2)
        .map(str::to_uppercase)
        .unwrap_or_else(|| name.split('-').next().unwrap_or("?").to_uppercase())
}

// ---- Glyphs -------------------------------------------------------------------------------

/// Mindoms's own mark: a rounded "m" drawn as two arches, inside `r`.
pub fn draw_logo(ctx: &ID2D1DeviceContext, r: RectF, c: Color) -> Result<()> {
    let s = r.h.min(r.w) * 0.55;
    let x0 = r.x + (r.w - s) / 2.0;
    let y0 = r.y + (r.h - s) / 2.0;
    let w = s / 4.0;
    let stroke = (s * 0.13).max(1.4);
    // Three stems and two arches.
    for i in 0..3 {
        let x = x0 + w * 0.5 + i as f32 * w * 1.5;
        paint::line(ctx, x, y0 + s * 0.35, x, y0 + s, stroke, c)?;
    }
    for i in 0..2 {
        let cx = x0 + w * 1.25 + i as f32 * w * 1.5;
        let rx = w * 0.75;
        // Approximate each arch with a few segments.
        let mut prev = (cx - rx, y0 + s * 0.35);
        for k in 1..=8 {
            let a = std::f32::consts::PI * (1.0 - k as f32 / 8.0);
            let p = (cx + rx * a.cos(), y0 + s * 0.35 - rx * 0.9 * a.sin());
            paint::line(ctx, prev.0, prev.1, p.0, p.1, stroke, c)?;
            prev = p;
        }
    }
    Ok(())
}

/// Two stacked switches.
pub fn draw_control_center(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    c: Color,
) -> Result<()> {
    let w = size;
    let h = size * 0.36;
    let stroke = (size * 0.08).max(1.0);
    for (i, knob_right) in [(0, false), (1, true)] {
        let y = cy - size * 0.42 + i as f32 * size * 0.48;
        let r = RectF::new(cx - w / 2.0, y, w, h);
        paint::stroke_rounded(ctx, r, h / 2.0, stroke, c)?;
        let kx = if knob_right {
            r.x + w - h / 2.0
        } else {
            r.x + h / 2.0
        };
        paint::fill_circle(ctx, kx, y + h / 2.0, h * 0.32, c)?;
    }
    Ok(())
}

/// Magnifier.
pub fn draw_search(ctx: &ID2D1DeviceContext, cx: f32, cy: f32, size: f32, c: Color) -> Result<()> {
    let r = size * 0.32;
    let stroke = (size * 0.1).max(1.2);
    let ox = cx - size * 0.1;
    let oy = cy - size * 0.1;
    paint::stroke_rounded(
        ctx,
        RectF::new(ox - r, oy - r, r * 2.0, r * 2.0),
        r,
        stroke,
        c,
    )?;
    let d = r * std::f32::consts::FRAC_1_SQRT_2;
    paint::line(
        ctx,
        ox + d,
        oy + d,
        cx + size * 0.4,
        cy + size * 0.4,
        stroke,
        c,
    )
}

/// Battery outline with fill level and an optional bolt.
pub fn draw_battery(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    percent: u8,
    charging: bool,
    c: Color,
) -> Result<()> {
    let w = size * 1.35;
    let h = size * 0.62;
    let x = cx - w / 2.0;
    let y = cy - h / 2.0;
    let stroke = (size * 0.07).max(1.0);
    paint::stroke_rounded(
        ctx,
        RectF::new(x, y, w, h),
        h * 0.3,
        stroke,
        c.with_alpha(c.a * 0.55),
    )?;
    paint::fill_rounded(
        ctx,
        RectF::new(x + w + stroke * 0.5, cy - h * 0.18, stroke * 1.6, h * 0.36),
        stroke,
        c.with_alpha(c.a * 0.55),
    )?;
    let inset = stroke * 1.8;
    let fw = (w - inset * 2.0) * (percent.min(100) as f32 / 100.0);
    paint::fill_rounded(
        ctx,
        RectF::new(x + inset, y + inset, fw.max(1.0), h - inset * 2.0),
        h * 0.18,
        c,
    )?;
    if charging {
        let k = h * 0.45;
        let pts = [
            (cx + k * 0.15, cy - k),
            (cx - k * 0.35, cy + k * 0.1),
            (cx + k * 0.05, cy + k * 0.1),
            (cx - k * 0.15, cy + k),
            (cx + k * 0.35, cy - k * 0.1),
            (cx - k * 0.05, cy - k * 0.1),
            (cx + k * 0.15, cy - k),
        ];
        for p in pts.windows(2) {
            paint::line(ctx, p[0].0, p[0].1, p[1].0, p[1].1, stroke, c)?;
        }
    }
    Ok(())
}

/// Chevron for the tray overflow button.
pub fn draw_chevron(ctx: &ID2D1DeviceContext, cx: f32, cy: f32, size: f32, c: Color) -> Result<()> {
    let s = size * 0.25;
    let stroke = (size * 0.09).max(1.1);
    for dx in [-s * 0.6, s * 0.6] {
        paint::line(
            ctx,
            cx + dx + s * 0.5,
            cy - s,
            cx + dx - s * 0.5,
            cy,
            stroke,
            c,
        )?;
        paint::line(
            ctx,
            cx + dx - s * 0.5,
            cy,
            cx + dx + s * 0.5,
            cy + s,
            stroke,
            c,
        )?;
    }
    Ok(())
}

/// Wi-Fi fan: a dot and three arcs; arcs above the signal level are dimmed (MB-27).
pub fn draw_wifi(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    bars: u8,
    connected: bool,
    c: Color,
) -> Result<()> {
    let stroke = (size * 0.1).max(1.2);
    let base_y = cy + size * 0.36;
    let dim = c.with_alpha(c.a * 0.3);
    paint::fill_circle(ctx, cx, base_y - stroke * 0.3, stroke * 0.85, c)?;
    for i in 1..=3u8 {
        let r = size * 0.26 * i as f32;
        let col = if connected && i <= bars { c } else { dim };
        paint::arc(ctx, cx, base_y, r, 225.0, 90.0, stroke, col)?;
    }
    Ok(())
}

/// Speaker with sound waves by level, a cross when muted, or headphones (MB-29).
#[allow(clippy::too_many_arguments)]
pub fn draw_sound(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    percent: u8,
    muted: bool,
    headphones: bool,
    c: Color,
) -> Result<()> {
    let stroke = (size * 0.09).max(1.1);
    if headphones {
        let r = size * 0.36;
        paint::arc(ctx, cx, cy, r, 180.0, 180.0, stroke, c)?;
        for dx in [-r, r] {
            paint::fill_rounded(
                ctx,
                RectF::new(
                    cx + dx - size * 0.1,
                    cy - size * 0.02,
                    size * 0.2,
                    size * 0.36,
                ),
                size * 0.06,
                c,
            )?;
        }
        return Ok(());
    }
    let x0 = cx - size * 0.42;
    let body = [
        (x0, cy - size * 0.14),
        (x0 + size * 0.16, cy - size * 0.14),
        (x0 + size * 0.38, cy - size * 0.36),
        (x0 + size * 0.38, cy + size * 0.36),
        (x0 + size * 0.16, cy + size * 0.14),
        (x0, cy + size * 0.14),
    ];
    paint::fill_polygon(ctx, &body, c)?;
    let wx = x0 + size * 0.38;
    if muted {
        let s = size * 0.14;
        let mx = wx + size * 0.3;
        paint::line(ctx, mx - s, cy - s, mx + s, cy + s, stroke, c)?;
        paint::line(ctx, mx - s, cy + s, mx + s, cy - s, stroke, c)?;
        return Ok(());
    }
    let waves = match percent {
        0 => 0,
        1..=33 => 1,
        34..=66 => 2,
        _ => 3,
    };
    for i in 1..=3u8 {
        let col = if i <= waves {
            c
        } else {
            c.with_alpha(c.a * 0.3)
        };
        paint::arc(
            ctx,
            wx - size * 0.06,
            cy,
            size * 0.16 * i as f32,
            -45.0,
            90.0,
            stroke,
            col,
        )?;
    }
    Ok(())
}

/// Bluetooth rune drawn from lines (MB-29).
pub fn draw_bluetooth(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    size: f32,
    c: Color,
) -> Result<()> {
    let stroke = (size * 0.08).max(1.1);
    let h = size * 0.42;
    let w = size * 0.2;
    let pts = [
        (cx - w, cy - h * 0.5),
        (cx + w, cy + h * 0.5),
        (cx, cy + h),
        (cx, cy - h),
        (cx + w, cy - h * 0.5),
        (cx - w, cy + h * 0.5),
    ];
    for p in pts.windows(2) {
        paint::line(ctx, p[0].0, p[0].1, p[1].0, p[1].1, stroke, c)?;
    }
    Ok(())
}

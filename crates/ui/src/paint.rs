//! Small drawing helpers on top of Direct2D.

use mindoms_core::tokens::Rgb;
use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1DeviceContext, ID2D1SolidColorBrush,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows_numerics::Vector2;

/// A colour, straight alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_rgb(c: Rgb, a: f32) -> Self {
        Self::rgba(
            c.0 as f32 / 255.0,
            c.1 as f32 / 255.0,
            c.2 as f32 / 255.0,
            a,
        )
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

/// Rectangle in DIPs.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    fn d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

pub fn brush(ctx: &ID2D1DeviceContext, c: Color) -> Result<ID2D1SolidColorBrush> {
    // SAFETY: valid colour.
    unsafe { ctx.CreateSolidColorBrush(&c.d2d(), None) }
}

pub fn fill_rect(ctx: &ID2D1DeviceContext, r: RectF, c: Color) -> Result<()> {
    let b = brush(ctx, c)?;
    // SAFETY: valid brush and rectangle.
    unsafe { ctx.FillRectangle(&r.d2d(), &b) };
    Ok(())
}

pub fn fill_rounded(ctx: &ID2D1DeviceContext, r: RectF, radius: f32, c: Color) -> Result<()> {
    let b = brush(ctx, c)?;
    let rr = D2D1_ROUNDED_RECT {
        rect: r.d2d(),
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: valid brush and shape.
    unsafe { ctx.FillRoundedRectangle(&rr, &b) };
    Ok(())
}

pub fn stroke_rounded(
    ctx: &ID2D1DeviceContext,
    r: RectF,
    radius: f32,
    width: f32,
    c: Color,
) -> Result<()> {
    let b = brush(ctx, c)?;
    let half = width / 2.0;
    let rr = D2D1_ROUNDED_RECT {
        rect: RectF::new(r.x + half, r.y + half, r.w - width, r.h - width).d2d(),
        radiusX: (radius - half).max(0.0),
        radiusY: (radius - half).max(0.0),
    };
    // SAFETY: valid brush and shape.
    unsafe { ctx.DrawRoundedRectangle(&rr, &b, width, None) };
    Ok(())
}

pub fn fill_circle(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    radius: f32,
    c: Color,
) -> Result<()> {
    let b = brush(ctx, c)?;
    let e = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
        point: Vector2 { x: cx, y: cy },
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: valid brush and shape.
    unsafe { ctx.FillEllipse(&e, &b) };
    Ok(())
}

pub fn line(
    ctx: &ID2D1DeviceContext,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    width: f32,
    c: Color,
) -> Result<()> {
    let b = brush(ctx, c)?;
    // SAFETY: valid brush.
    unsafe {
        ctx.DrawLine(
            Vector2 { x: x0, y: y0 },
            Vector2 { x: x1, y: y1 },
            &b,
            width,
            None,
        )
    };
    Ok(())
}

/// Draw a laid-out text with its top-left at `(x, y)`.
pub fn text(
    ctx: &ID2D1DeviceContext,
    layout: &IDWriteTextLayout,
    x: f32,
    y: f32,
    c: Color,
) -> Result<()> {
    let b = brush(ctx, c)?;
    // SAFETY: valid layout and brush.
    unsafe {
        ctx.DrawTextLayout(
            Vector2 { x, y },
            layout,
            &b,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        )
    };
    Ok(())
}

/// Draw a bitmap scaled into `r`.
pub fn bitmap(ctx: &ID2D1DeviceContext, bmp: &ID2D1Bitmap, r: RectF, opacity: f32) -> Result<()> {
    // SAFETY: valid bitmap.
    unsafe {
        ctx.DrawBitmap(
            bmp,
            Some(&r.d2d()),
            opacity,
            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            None,
            None,
        )
    };
    Ok(())
}

fn path(
    ctx: &ID2D1DeviceContext,
    build: impl FnOnce(&windows::Win32::Graphics::Direct2D::Common::ID2D1SimplifiedGeometrySink),
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry> {
    // SAFETY: the sink is closed before the geometry is used.
    unsafe {
        let geo = ctx.GetFactory()?.CreatePathGeometry()?;
        let sink = geo.Open()?;
        build(&sink);
        sink.Close()?;
        Ok(geo)
    }
}

/// Stroke a circular arc. Angles in degrees, 0 = right, clockwise (y points down).
#[allow(clippy::too_many_arguments)]
pub fn arc(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    r: f32,
    start_deg: f32,
    sweep_deg: f32,
    width: f32,
    c: Color,
) -> Result<()> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_SIZE_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        ID2D1GeometrySink, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL,
        D2D1_SWEEP_DIRECTION_CLOCKWISE,
    };
    let at = |a: f32| Vector2 {
        x: cx + r * a.to_radians().cos(),
        y: cy + r * a.to_radians().sin(),
    };
    let geo = path(ctx, |sink| {
        // SAFETY: an open sink; the arc segment needs the full geometry sink interface.
        unsafe {
            sink.BeginFigure(at(start_deg), D2D1_FIGURE_BEGIN_HOLLOW);
            if let Ok(g) = sink.cast::<ID2D1GeometrySink>() {
                g.AddArc(&D2D1_ARC_SEGMENT {
                    point: at(start_deg + sweep_deg),
                    size: D2D_SIZE_F {
                        width: r,
                        height: r,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if sweep_deg.abs() > 180.0 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
    })?;
    let b = brush(ctx, c)?;
    // SAFETY: valid geometry and brush.
    unsafe { ctx.DrawGeometry(&geo, &b, width, None) };
    Ok(())
}

/// Fill a closed polygon.
pub fn fill_polygon(ctx: &ID2D1DeviceContext, pts: &[(f32, f32)], c: Color) -> Result<()> {
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    };
    let Some(first) = pts.first() else {
        return Ok(());
    };
    let rest: Vec<Vector2> = pts[1..].iter().map(|&(x, y)| Vector2 { x, y }).collect();
    let geo = path(ctx, |sink| {
        // SAFETY: an open sink.
        unsafe {
            sink.BeginFigure(
                Vector2 {
                    x: first.0,
                    y: first.1,
                },
                D2D1_FIGURE_BEGIN_FILLED,
            );
            sink.AddLines(&rest);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
    })?;
    let b = brush(ctx, c)?;
    // SAFETY: valid geometry and brush.
    unsafe { ctx.FillGeometry(&geo, &b, None) };
    Ok(())
}

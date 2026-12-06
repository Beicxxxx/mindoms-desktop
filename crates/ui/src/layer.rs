//! A shell window drawn with Composition: an optional glass visual under a Direct2D content
//! surface. The window itself has no redirection bitmap; all pixels come from the visuals.

use windows::core::{Interface, Result};
use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Win32::Foundation::{HWND, POINT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorDesktopInterop,
};
use windows::UI::Composition::{
    CompositionDrawingSurface, ContainerVisual, Desktop::DesktopWindowTarget, SpriteVisual,
};
use windows_numerics::{Vector2, Vector3};

use crate::device::Graphics;
use crate::glass::{self, GlassParams};

/// `DWMWA_USE_HOSTBACKDROPBRUSH` (Windows 11): lets the host backdrop brush see behind us.
const DWMWA_USE_HOSTBACKDROPBRUSH: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(17);

pub struct Layer {
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    glass: SpriteVisual,
    content: SpriteVisual,
    surface: CompositionDrawingSurface,
    interop: ICompositionDrawingSurfaceInterop,
    size: (i32, i32),
    /// Pixels per DIP (DPI / 96).
    pub scale: f32,
}

impl Layer {
    /// Attach to `hwnd`, which must have been created with `WS_EX_NOREDIRECTIONBITMAP`.
    pub fn new(g: &Graphics, hwnd: HWND) -> Result<Self> {
        let on = windows::core::BOOL(1);
        // SAFETY: the attribute takes a BOOL.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &on as *const _ as *const _,
                4,
            );
        }
        let interop: ICompositorDesktopInterop = g.compositor.cast()?;
        // SAFETY: valid window owned by this thread.
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = g.compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        target.SetRoot(&root)?;

        let glass = g.compositor.CreateSpriteVisual()?;
        let content = g.compositor.CreateSpriteVisual()?;
        let surface = g.comp_device.CreateDrawingSurface(
            Size {
                Width: 1.0,
                Height: 1.0,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let surface_interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
        content.SetBrush(&g.compositor.CreateSurfaceBrushWithSurface(&surface)?)?;
        root.Children()?.InsertAtBottom(&glass)?;
        root.Children()?.InsertAtTop(&content)?;
        Ok(Self {
            _target: target,
            root,
            glass,
            content,
            surface,
            interop: surface_interop,
            size: (1, 1),
            scale: 1.0,
        })
    }

    /// Set or clear the glass background, with an optional corner radius (pixels).
    pub fn set_glass(
        &self,
        g: &Graphics,
        params: Option<GlassParams>,
        radius_px: f32,
    ) -> Result<()> {
        match params {
            Some(p) => {
                self.glass.SetBrush(&glass::brush(&g.compositor, p)?)?;
                self.glass.SetIsVisible(true)?;
            }
            None => self.glass.SetIsVisible(false)?,
        }
        if radius_px > 0.0 {
            let geo = g.compositor.CreateRoundedRectangleGeometry()?;
            geo.SetCornerRadius(Vector2 {
                x: radius_px,
                y: radius_px,
            })?;
            geo.SetSize(Vector2 {
                x: self.size.0 as f32,
                y: self.size.1 as f32,
            })?;
            self.root
                .SetClip(&g.compositor.CreateGeometricClipWithGeometry(&geo)?)?;
        } else {
            self.root.SetClip(None)?;
        }
        Ok(())
    }

    /// Change only the corner radius of the clip (pixels), keeping the glass brush.
    pub fn set_corner_radius(&self, g: &Graphics, radius_px: f32) -> Result<()> {
        if radius_px <= 0.0 {
            return self.root.SetClip(None);
        }
        let geo = g.compositor.CreateRoundedRectangleGeometry()?;
        geo.SetCornerRadius(Vector2 {
            x: radius_px,
            y: radius_px,
        })?;
        geo.SetSize(Vector2 {
            x: self.size.0 as f32,
            y: self.size.1 as f32,
        })?;
        self.root
            .SetClip(&g.compositor.CreateGeometricClipWithGeometry(&geo)?)
    }

    /// Place the glass inside the window (for windows larger than their glass, e.g. the Dock
    /// window that also holds magnified icons).
    pub fn set_glass_rect(&self, x: f32, y: f32, w: f32, h: f32) -> Result<()> {
        self.glass.SetOffset(Vector3 { x, y, z: 0.0 })?;
        self.glass.SetSize(Vector2 { x: w, y: h })
    }

    /// Resize to `w` × `h` pixels.
    pub fn resize(&mut self, w: i32, h: i32) -> Result<()> {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == self.size {
            return Ok(());
        }
        self.size = (w, h);
        // SAFETY: plain resize.
        unsafe {
            self.interop.Resize(SIZE { cx: w, cy: h })?;
        }
        let v = Vector2 {
            x: w as f32,
            y: h as f32,
        };
        self.content.SetSize(v)?;
        self.glass.SetSize(v)?;
        Ok(())
    }

    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    /// Draw the content surface. The closure gets a cleared context whose units are DIPs.
    pub fn draw(&self, f: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<()> {
        let mut offset = POINT::default();
        // SAFETY: BeginDraw/EndDraw are paired below; the context is only used in between.
        unsafe {
            let ctx: ID2D1DeviceContext = self.interop.BeginDraw(None, &mut offset)?;
            let dpi = 96.0 * self.scale;
            ctx.SetDpi(dpi, dpi);
            ctx.SetTransform(&windows_numerics::Matrix3x2::translation(
                offset.x as f32 / self.scale,
                offset.y as f32 / self.scale,
            ));
            ctx.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            let r = f(&ctx);
            self.interop.EndDraw()?;
            r
        }
    }

    /// The surface, e.g. to reuse it as a brush elsewhere.
    pub fn surface(&self) -> &CompositionDrawingSurface {
        &self.surface
    }
}

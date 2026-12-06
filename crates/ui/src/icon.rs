//! Icons: `HICON` → Direct2D bitmap through WIC.

use windows::core::Result;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapPaletteTypeMedianCut,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;

/// Convert an icon to a premultiplied BGRA bitmap usable on `ctx`.
pub fn bitmap_from_hicon(
    wic: &IWICImagingFactory,
    ctx: &ID2D1DeviceContext,
    icon: HICON,
) -> Result<ID2D1Bitmap1> {
    // SAFETY: plain WIC / Direct2D calls on valid objects.
    unsafe {
        let src = wic.CreateBitmapFromHICON(icon)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &src,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )?;
        ctx.CreateBitmapFromWicBitmap(&conv, None)
    }
}

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DeleteDC, DeleteObject, FillRect,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, DI_NORMAL};

use crate::paint::Color;

/// Draw `icon` at `size` × `size` pixels on a solid background; returns BGRX pixels.
fn render_on(icon: HICON, size: i32, background: u32) -> Option<Vec<u8>> {
    // SAFETY: GDI objects are created, selected and released within this function.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let old = SelectObject(dc, HGDIOBJ(dib.0));
        let brush = CreateSolidBrush(COLORREF(background));
        let r = RECT {
            left: 0,
            top: 0,
            right: size,
            bottom: size,
        };
        FillRect(dc, &r, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
        let ok = DrawIconEx(dc, 0, 0, icon, size, size, 0, None, DI_NORMAL).is_ok();
        let out = ok.then(|| {
            std::slice::from_raw_parts(bits as *const u8, (size * size * 4) as usize).to_vec()
        });
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(dc);
        out
    }
}

/// Monochrome tray icon in `color` (MB-24), rendered at `size` pixels (callers pass 4× the
/// drawn size and let Direct2D scale down, which avoids jagged edges).
pub fn mono_bitmap(
    ctx: &ID2D1DeviceContext,
    icon: HICON,
    size: i32,
    color: Color,
) -> Result<ID2D1Bitmap1> {
    let fail = || windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL);
    let black = render_on(icon, size, 0x000000).ok_or_else(fail)?;
    let white = render_on(icon, size, 0xFFFFFF).ok_or_else(fail)?;
    let mask = mindoms_core::tray::mono_mask(&black, &white);
    let mut px = Vec::with_capacity(mask.len() * 4);
    for a in mask {
        let a = a as f32 / 255.0 * color.a;
        px.extend_from_slice(&[
            (color.b * a * 255.0).round() as u8,
            (color.g * a * 255.0).round() as u8,
            (color.r * a * 255.0).round() as u8,
            (a * 255.0).round() as u8,
        ]);
    }
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    // SAFETY: `px` holds size × size premultiplied BGRA pixels with the given pitch.
    unsafe {
        ctx.CreateBitmap(
            D2D_SIZE_U {
                width: size as u32,
                height: size as u32,
            },
            Some(px.as_ptr().cast()),
            (size * 4) as u32,
            &props,
        )
    }
}

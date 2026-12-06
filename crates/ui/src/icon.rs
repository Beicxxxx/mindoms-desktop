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

/// Premultiplied BGRA pixels, top row first.
#[derive(Debug, Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Make straight-alpha pixels premultiplied, unless they already are. Shell images are
/// documented as 32-bit with alpha but not as premultiplied or not; a colour channel above its
/// alpha can only happen in straight alpha, so that decides it.
pub fn ensure_premultiplied(data: &mut [u8]) {
    let (px, _) = data.as_chunks_mut::<4>();
    let straight = px.iter().any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]);
    if !straight {
        return;
    }
    for p in px {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
}

/// The shell's image for `parsing_name` (a path, `shell:` name or `shell:AppsFolder\<AUMID>`),
/// icon only, at about `size` pixels. The calling thread must have COM initialized. This can
/// take a while for slow drives, so callers run it off the UI thread.
pub fn shell_image(parsing_name: &str, size: i32) -> Option<Pixels> {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
    };
    let name = windows::core::HSTRING::from(parsing_name);
    // SAFETY: plain shell and GDI calls; the bitmap is deleted below.
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&name, None).ok()?;
        let hbm = f
            .GetImage(
                SIZE { cx: size, cy: size },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let mut bm = BITMAP::default();
        GetObjectW(
            HGDIOBJ(hbm.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        );
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        let mut out = None;
        if w > 0 && h > 0 {
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut data = vec![0u8; (w * h * 4) as usize];
            let dc = GetDC(None);
            let lines = GetDIBits(
                dc,
                hbm,
                0,
                h as u32,
                Some(data.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, dc);
            if lines == h {
                ensure_premultiplied(&mut data);
                out = Some(Pixels {
                    width: w as u32,
                    height: h as u32,
                    data,
                });
            }
        }
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        out
    }
}

/// Upload pixels as a Direct2D bitmap.
pub fn bitmap_from_pixels(ctx: &ID2D1DeviceContext, p: &Pixels) -> Result<ID2D1Bitmap1> {
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
    };
    use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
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
    // SAFETY: `p.data` holds width × height premultiplied BGRA pixels.
    unsafe {
        ctx.CreateBitmap(
            D2D_SIZE_U {
                width: p.width,
                height: p.height,
            },
            Some(p.data.as_ptr().cast()),
            p.width * 4,
            &props,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplies_straight_alpha() {
        let mut d = vec![255, 255, 255, 128, 0, 0, 0, 0];
        ensure_premultiplied(&mut d);
        assert_eq!(&d[..4], &[128, 128, 128, 128]);
    }

    #[test]
    fn keeps_premultiplied() {
        let mut d = vec![100, 50, 20, 128, 10, 10, 10, 255];
        let before = d.clone();
        ensure_premultiplied(&mut d);
        assert_eq!(d, before);
    }
}

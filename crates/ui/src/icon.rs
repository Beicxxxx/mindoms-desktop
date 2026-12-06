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

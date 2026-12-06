//! Wallpaper brightness under a transparent menu bar (MB-03), measured on a worker thread.
//! The UI thread asks with `request`; the worker reads the wallpaper image through
//! `IDesktopWallpaper` and WIC, stores the brightness, and calls back. It also re-checks
//! every 30 s while asked to, so slideshows are followed.

use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use mindoms_core::geometry::Rect;
use mindoms_core::wallpaper::{self, Position};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED,
};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};

/// What to measure: the monitor rect and how many pixels the bar covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    pub monitor: Rect,
    pub strip_px: u32,
}

static TX: OnceLock<Mutex<Sender<Option<Ask>>>> = OnceLock::new();
static LAST: Mutex<Option<f32>> = Mutex::new(None);

/// The last measured brightness, 0–1.
pub fn brightness() -> Option<f32> {
    LAST.lock().ok().and_then(|g| *g)
}

/// Start the worker. `changed` runs on the worker after a new brightness is stored.
pub fn start(changed: impl Fn() + Send + 'static) {
    let (tx, rx) = channel::<Option<Ask>>();
    if TX.set(Mutex::new(tx)).is_err() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("wallpaper".into())
        .spawn(move || {
            // SAFETY: first COM call on this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut ask: Option<Ask> = None;
            loop {
                match rx.recv_timeout(Duration::from_secs(30)) {
                    Ok(a) => ask = a,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                let Some(a) = ask else { continue };
                let b = measure(a);
                let changed_now = LAST
                    .lock()
                    .map(|mut g| {
                        let differs = match (*g, b) {
                            (Some(x), Some(y)) => (x - y).abs() > 0.005,
                            (x, y) => x.is_some() != y.is_some(),
                        };
                        *g = b;
                        differs
                    })
                    .unwrap_or(false);
                if changed_now {
                    changed();
                }
            }
        });
}

/// Ask for a (re)measurement; `None` stops the periodic checks (glass background).
pub fn request(ask: Option<Ask>) {
    if let Some(tx) = TX.get().and_then(|m| m.lock().ok()) {
        let _ = tx.send(ask);
    }
}

fn take_string(p: windows::core::PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a COM-allocated string we now own.
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn measure(a: Ask) -> Option<f32> {
    // SAFETY: plain COM calls on this MTA thread.
    unsafe {
        let dw: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
        let mut path = None;
        for i in 0..dw.GetMonitorDevicePathCount().unwrap_or(0) {
            let Some(id) = dw.GetMonitorDevicePathAt(i).ok().and_then(take_string) else {
                continue;
            };
            let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
            let r = dw.GetMonitorRECT(PCWSTR(wide.as_ptr())).ok()?;
            if r.left == a.monitor.left && r.top == a.monitor.top {
                path = dw
                    .GetWallpaper(PCWSTR(wide.as_ptr()))
                    .ok()
                    .and_then(take_string);
                break;
            }
        }
        let background = || {
            let c = dw.GetBackgroundColor().ok()?.0;
            Some(wallpaper::brightness(
                (c & 0xFF) as u8,
                ((c >> 8) & 0xFF) as u8,
                ((c >> 16) & 0xFF) as u8,
            ))
        };
        let path = match path {
            Some(p) if !p.is_empty() => p,
            // A solid colour desktop.
            _ => return background(),
        };
        let pos = Position::from_raw(dw.GetPosition().map(|p| p.0).unwrap_or(4));
        match image_brightness(&path, a, pos) {
            Ok(Some(b)) => Some(b),
            Ok(None) => background(),
            Err(e) => {
                tracing::warn!("cannot read the wallpaper {path}: {e}");
                None
            }
        }
    }
}

fn image_brightness(path: &str, a: Ask, pos: Position) -> windows::core::Result<Option<f32>> {
    // SAFETY: WIC objects used on this thread only; buffers sized from the clip rect.
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let decoder = wic.CreateDecoderFromFilename(
            PCWSTR(wide.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        let mon = (a.monitor.width() as u32, a.monitor.height() as u32);
        let Some((x, y, cw, ch)) = wallpaper::strip_under_bar((w, h), mon, a.strip_px, pos) else {
            return Ok(None);
        };
        let clipper = wic.CreateBitmapClipper()?;
        clipper.Initialize(
            &frame,
            &WICRect {
                X: x as i32,
                Y: y as i32,
                Width: cw as i32,
                Height: ch as i32,
            },
        )?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &clipper.cast::<IWICBitmapSource>()?,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let stride = cw as usize * 4;
        let mut buf = vec![0u8; stride * ch as usize];
        conv.CopyPixels(std::ptr::null(), stride as u32, &mut buf)?;
        Ok(wallpaper::average_brightness(&buf, cw, ch, stride))
    }
}

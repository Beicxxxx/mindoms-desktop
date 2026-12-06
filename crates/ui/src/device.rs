//! Per-thread graphics objects: Direct3D 11 → Direct2D → Composition graphics device, plus the
//! DirectWrite and WIC factories and the Composition compositor.
//!
//! Composition needs a dispatcher queue on the UI thread; [`Graphics::new`] creates it.

use windows::core::{Interface, Result};
use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Device, ID2D1Factory1, D2D1_DEBUG_LEVEL_NONE, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory7, DWRITE_FACTORY_TYPE_SHARED,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
};
use windows::UI::Composition::{CompositionGraphicsDevice, Compositor};

use crate::text::Fonts;

/// Everything a UI thread needs to draw.
pub struct Graphics {
    _queue: DispatcherQueueController,
    pub compositor: Compositor,
    pub d2d_factory: ID2D1Factory1,
    pub d2d_device: ID2D1Device,
    pub comp_device: CompositionGraphicsDevice,
    pub dwrite: IDWriteFactory7,
    pub wic: IWICImagingFactory,
    pub fonts: Fonts,
}

fn d3d_device(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: out pointer valid for the call.
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    device.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))
}

impl Graphics {
    /// Create the graphics stack for the calling thread (which must run a message loop).
    pub fn new() -> Result<Self> {
        // SAFETY: COM initialisation for this thread; repeated calls are harmless.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        // SAFETY: plain struct argument.
        let queue = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })?
        };
        let compositor = Compositor::new()?;

        let options = D2D1_FACTORY_OPTIONS {
            debugLevel: D2D1_DEBUG_LEVEL_NONE,
        };
        // SAFETY: valid options.
        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&options))? };
        // Hardware first; WARP (software) when no usable GPU driver is present.
        let d3d = d3d_device(D3D_DRIVER_TYPE_HARDWARE).or_else(|e| {
            tracing::warn!("no hardware Direct3D device ({e}); using WARP");
            d3d_device(D3D_DRIVER_TYPE_WARP)
        })?;
        let dxgi: IDXGIDevice = d3d.cast()?;
        // SAFETY: valid DXGI device.
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi)? };
        let interop: ICompositorInterop = compositor.cast()?;
        // SAFETY: valid Direct2D device.
        let comp_device = unsafe { interop.CreateGraphicsDevice(&d2d_device)? };

        // SAFETY: plain factory creation.
        let dwrite: IDWriteFactory7 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        // SAFETY: standard in-process COM server.
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let fonts = Fonts::new(&dwrite)?;

        Ok(Self {
            _queue: queue,
            compositor,
            d2d_factory,
            d2d_device,
            comp_device,
            dwrite,
            wic,
            fonts,
        })
    }
}

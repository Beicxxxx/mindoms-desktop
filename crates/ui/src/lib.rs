//! Mindoms UI layer.
//!
//! This crate will hold the Direct2D / DirectComposition rendering and widget code shared by
//! the menu bar, the Dock and the desktop. For now it only exposes Direct2D factory creation.

use windows::core::Result;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory1, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE_SINGLE_THREADED,
};

/// Create a single-threaded Direct2D factory.
pub fn create_d2d_factory() -> Result<ID2D1Factory1> {
    let options = D2D1_FACTORY_OPTIONS::default();
    // SAFETY: `options` is a valid, initialised struct that outlives the call.
    unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&options)) }
}

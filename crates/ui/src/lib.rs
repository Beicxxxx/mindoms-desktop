//! Mindoms UI layer: Direct2D / DirectWrite drawing on Windows.UI.Composition visuals, shared
//! by the menu bar, the Dock and the desktop.

#[cfg(not(windows))]
compile_error!("Mindoms targets Windows only (x86_64-pc-windows-msvc).");

pub mod device;
pub mod glass;
pub mod icon;
pub mod layer;
pub mod paint;
pub mod popup;
pub mod text;
pub mod theme;
pub mod window;

pub use device::Graphics;
pub use layer::Layer;
pub use paint::{Color, RectF};
pub use text::{Fonts, TextStyle, Weight};

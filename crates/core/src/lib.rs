//! Platform-independent Mindoms logic.
//!
//! Everything in this crate is pure Rust with no Windows API calls, so it can be unit-tested on
//! any host. The Windows processes (`mindoms-shell`, `mindoms-menubar`, `mindoms-dock`) feed it
//! data read from the system and act on its answers.
//!
//! Spec references such as `DK-40` point to the behaviour specs in `docs/specs/`.

pub mod apps;
pub mod atomic_file;
pub mod clock;
pub mod dock;
pub mod game;
pub mod geometry;
pub mod ipc;
pub mod menu;
pub mod menubar;
pub mod protect;
pub mod rename;
pub mod settings;
pub mod taskbar;
pub mod text;
pub mod tokens;
pub mod tray;
pub mod wallpaper;
pub mod watchdog;
pub mod workarea;

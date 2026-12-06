//! Shared Windows plumbing for every Mindoms process.
//!
//! The platform-independent rules live in `mindoms-core`; this crate reads facts from Windows,
//! performs side effects, and hands the facts to the core.

#[cfg(not(windows))]
compile_error!("Mindoms targets Windows only (x86_64-pc-windows-msvc).");

pub mod apps;
pub mod crash;
pub mod heartbeat;
pub mod ipc;
pub mod logging;
pub mod msgloop;
pub mod paths;
pub mod protect;
pub mod rename;
pub mod settings;
pub mod time;
pub mod win;
pub mod windows_info;

/// Product name shown in logs and window titles.
pub const PRODUCT_NAME: &str = "Mindoms";

/// Version of the Mindoms workspace this binary was built from.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Window class names of Mindoms windows start with this prefix, so any process can tell a
/// Mindoms shell window apart (APP-01 "外壳窗口").
pub const WINDOW_CLASS_PREFIX: &str = "Mindoms.";

/// The separate processes that make up the Mindoms shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Component {
    MenuBar,
    Dock,
    Desktop,
}

impl Component {
    /// Every component the supervisor starts, in start order. The desktop process is a
    /// placeholder in M1 (Explorer keeps the desktop), so it is not started.
    pub const ALL: [Component; 2] = [Component::MenuBar, Component::Dock];

    /// File stem of the component's executable (without `.exe`).
    pub const fn executable_stem(self) -> &'static str {
        match self {
            Component::MenuBar => "mindoms-menubar",
            Component::Dock => "mindoms-dock",
            Component::Desktop => "mindoms-desktop",
        }
    }

    pub fn from_stem(stem: &str) -> Option<Component> {
        [Component::MenuBar, Component::Dock, Component::Desktop]
            .into_iter()
            .find(|c| c.executable_stem() == stem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_stems_are_unique() {
        let all = [Component::MenuBar, Component::Dock, Component::Desktop];
        let mut stems: Vec<_> = all.iter().map(|c| c.executable_stem()).collect();
        stems.sort_unstable();
        stems.dedup();
        assert_eq!(stems.len(), all.len());
        for c in all {
            assert_eq!(Component::from_stem(c.executable_stem()), Some(c));
        }
    }
}

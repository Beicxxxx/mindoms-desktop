//! Shared building blocks for every Mindoms process: settings, IPC and logging.

#[cfg(not(windows))]
compile_error!("Mindoms targets Windows only (x86_64-pc-windows-msvc).");

pub mod ipc;
pub mod logging;
pub mod settings;

/// Product name shown in logs and window titles.
pub const PRODUCT_NAME: &str = "Mindoms";

/// Version of the Mindoms workspace this binary was built from.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The separate processes that make up the Mindoms shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    MenuBar,
    Dock,
    Desktop,
}

impl Component {
    /// Every component the supervisor starts, in start order.
    pub const ALL: [Component; 3] = [Component::Desktop, Component::MenuBar, Component::Dock];

    /// File stem of the component's executable (without `.exe`).
    pub const fn executable_stem(self) -> &'static str {
        match self {
            Component::MenuBar => "mindoms-menubar",
            Component::Dock => "mindoms-dock",
            Component::Desktop => "mindoms-desktop",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_stems_are_unique() {
        let mut stems: Vec<_> = Component::ALL.iter().map(|c| c.executable_stem()).collect();
        stems.sort_unstable();
        stems.dedup();
        assert_eq!(stems.len(), Component::ALL.len());
    }
}

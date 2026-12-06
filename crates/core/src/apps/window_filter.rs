//! Which top-level windows count as app windows (APP-01). Same rules as the Windows taskbar and
//! Alt+Tab.

/// Facts about one top-level window, read by the caller from the system.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowFacts {
    pub visible: bool,
    /// DWM cloaked (e.g. on another virtual desktop, or a suspended UWP frame).
    pub cloaked: bool,
    /// Created by a Mindoms process.
    pub is_shell: bool,
    /// The desktop window, or a Windows taskbar window.
    pub is_desktop_or_taskbar: bool,
    /// `WS_EX_APPWINDOW`.
    pub ex_appwindow: bool,
    /// `WS_EX_TOOLWINDOW`.
    pub ex_toolwindow: bool,
    /// `WS_EX_NOACTIVATE`.
    pub ex_noactivate: bool,
    /// Has an owner window (`GW_OWNER`).
    pub has_owner: bool,
    /// Has a caption (`WS_CAPTION`).
    pub has_caption: bool,
    /// Title text is not empty.
    pub has_title: bool,
}

impl WindowFacts {
    /// Whether this window would itself show on the taskbar, ignoring its owners.
    fn shows_on_taskbar_alone(&self) -> bool {
        if !self.visible || self.cloaked || self.is_shell || self.is_desktop_or_taskbar {
            return false;
        }
        if self.ex_appwindow {
            return true;
        }
        !self.has_owner && !self.ex_toolwindow && !self.ex_noactivate && self.has_title
    }
}

/// Whether `w` is an app window. `owner_chain` lists its owners from nearest to the root.
pub fn is_app_window(w: &WindowFacts, owner_chain: &[WindowFacts]) -> bool {
    if !w.visible || w.cloaked || w.is_shell || w.is_desktop_or_taskbar {
        return false;
    }
    if w.ex_appwindow {
        return true;
    }
    if w.has_owner || w.ex_toolwindow || w.ex_noactivate {
        return is_orphaned_owned(w, owner_chain);
    }
    w.has_title
}

/// An owned window with a caption whose owner chain has no visible taskbar window — e.g. a
/// "Recover work?" dialog shown while the main window is hidden. Windows lists it in Alt+Tab,
/// so Mindoms must too.
fn is_orphaned_owned(w: &WindowFacts, owner_chain: &[WindowFacts]) -> bool {
    w.has_owner
        && w.has_caption
        && !w.ex_toolwindow
        && !w.ex_noactivate
        && !owner_chain.iter().any(WindowFacts::shows_on_taskbar_alone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn main_window() -> WindowFacts {
        WindowFacts {
            visible: true,
            has_caption: true,
            has_title: true,
            ..Default::default()
        }
    }

    #[test]
    fn plain_main_window_counts() {
        assert!(is_app_window(&main_window(), &[]));
    }

    #[test]
    fn untitled_or_hidden_or_shell_does_not() {
        let mut w = main_window();
        w.has_title = false;
        assert!(!is_app_window(&w, &[]));
        let mut w = main_window();
        w.cloaked = true;
        assert!(!is_app_window(&w, &[]));
        let mut w = main_window();
        w.is_shell = true;
        assert!(!is_app_window(&w, &[]));
    }

    #[test]
    fn appwindow_style_always_counts() {
        let mut w = main_window();
        w.ex_toolwindow = true;
        w.has_title = false;
        w.ex_appwindow = true;
        assert!(is_app_window(&w, &[]));
    }

    #[test]
    fn save_dialog_with_visible_owner_does_not_count() {
        let mut dlg = main_window();
        dlg.has_owner = true;
        assert!(!is_app_window(&dlg, &[main_window()]));
    }

    #[test]
    fn orphaned_dialog_counts() {
        let mut dlg = main_window();
        dlg.has_owner = true;
        let mut hidden_owner = main_window();
        hidden_owner.visible = false;
        assert!(is_app_window(&dlg, &[hidden_owner]));
    }

    #[test]
    fn tool_window_never_orphaned() {
        let mut w = main_window();
        w.ex_toolwindow = true;
        assert!(!is_app_window(&w, &[]));
    }
}

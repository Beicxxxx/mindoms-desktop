//! The application model shared by the Dock and the menu bar (spec 00, APP-xx).

pub mod activate;
pub mod chromium;
pub mod identity;
pub mod list;
pub mod package;
pub mod pinned;
pub mod versioned_path;
pub mod window_filter;

/// A top-level window handle, widened to 64 bits so this crate stays platform independent.
pub type WinId = u64;

/// Name for the "Open at Login" shortcut (APP-33): characters that cannot appear in a file
/// name become underscores.
pub fn startup_shortcut_name(app_name: &str) -> String {
    let mut s: String = app_name
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Windows drops trailing dots and spaces from file names.
    while s.ends_with(['.', ' ']) {
        s.pop();
    }
    if s.is_empty() {
        s.push('_');
    }
    s.push_str(".lnk");
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn startup_names() {
        assert_eq!(super::startup_shortcut_name("A/B: C?"), "A_B_ C_.lnk");
        assert_eq!(super::startup_shortcut_name("Foo. "), "Foo.lnk");
        assert_eq!(super::startup_shortcut_name("??"), "__.lnk");
    }
}

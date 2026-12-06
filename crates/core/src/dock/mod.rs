//! Dock maths and state machines (spec 05). Windows-free; the Dock process feeds in measured
//! values and draws the result.

pub mod autohide;
pub mod bounce;
pub mod drag;
pub mod layout;
pub mod magnify;
pub mod menu_pos;
pub mod poof;
pub mod smart_hide;

use crate::apps::identity::AppId;
use crate::apps::WinId;

/// One item in the Dock, in display order (DK-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockItem {
    App(AppId),
    Launcher,
    Separator,
    Downloads,
    Folder(String),
    Minimized(WinId),
    Trash,
}

impl DockItem {
    pub fn is_separator(&self) -> bool {
        matches!(self, DockItem::Separator)
    }
}

/// Build the item order of DK-10 from its parts.
pub fn item_order(
    apps: &[AppId],
    show_launcher: bool,
    show_separator: bool,
    show_downloads: bool,
    folders: &[String],
    minimized: &[WinId],
) -> Vec<DockItem> {
    let mut v = Vec::with_capacity(apps.len() + folders.len() + minimized.len() + 4);
    let mut apps_iter = apps.iter();
    // File manager first, then the launcher entry, then the remaining apps.
    if let Some(first) = apps_iter.next() {
        v.push(DockItem::App(first.clone()));
    }
    if show_launcher {
        v.push(DockItem::Launcher);
    }
    v.extend(apps_iter.cloned().map(DockItem::App));
    if show_separator {
        v.push(DockItem::Separator);
    }
    if show_downloads {
        v.push(DockItem::Downloads);
    }
    v.extend(folders.iter().cloned().map(DockItem::Folder));
    v.extend(minimized.iter().copied().map(DockItem::Minimized));
    v.push(DockItem::Trash);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    // DK-10a.
    #[test]
    fn default_order() {
        let apps = vec![
            AppId::FileManager,
            AppId::Exe("a".into()),
            AppId::Exe("b".into()),
        ];
        let v = item_order(&apps, true, true, true, &[], &[42]);
        assert_eq!(
            v,
            vec![
                DockItem::App(AppId::FileManager),
                DockItem::Launcher,
                DockItem::App(AppId::Exe("a".into())),
                DockItem::App(AppId::Exe("b".into())),
                DockItem::Separator,
                DockItem::Downloads,
                DockItem::Minimized(42),
                DockItem::Trash,
            ]
        );
    }
}

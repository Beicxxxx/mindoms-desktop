//! Menu models: converting a Win32 menu into Mindoms menu items (MB-12) and the generic menus
//! used when an app has no readable menu (MB-13).

/// Kind of a raw Win32 menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawKind {
    String,
    Separator,
    /// `MFT_OWNERDRAW` or a bitmap item: skipped.
    OwnerDraw,
}

/// Where a Win32 item lives, so its command can be sent back (MB-15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ItemRef {
    /// `HMENU` of the menu containing the item.
    pub menu: u64,
    /// Zero-based position in that menu.
    pub position: u32,
    /// `wID` of the item.
    pub command_id: u32,
}

/// A Win32 menu item as read with `GetMenuItemInfoW`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawItem {
    pub kind: RawKind,
    pub text: String,
    pub disabled: bool,
    pub checked: bool,
    pub item: ItemRef,
    pub submenu: Option<Vec<RawItem>>,
}

impl RawItem {
    pub fn string(text: &str, id: u32) -> Self {
        RawItem {
            kind: RawKind::String,
            text: text.to_owned(),
            disabled: false,
            checked: false,
            item: ItemRef {
                command_id: id,
                ..Default::default()
            },
            submenu: None,
        }
    }

    pub fn separator() -> Self {
        RawItem {
            kind: RawKind::Separator,
            text: String::new(),
            disabled: false,
            checked: false,
            item: ItemRef::default(),
            submenu: None,
        }
    }
}

/// A Mindoms menu item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    Separator,
    Command {
        label: String,
        shortcut: Option<String>,
        enabled: bool,
        checked: bool,
        item: ItemRef,
    },
    /// One level of submenu only; its children never contain submenus.
    Submenu {
        label: String,
        enabled: bool,
        children: Vec<MenuItem>,
    },
}

/// Remove mnemonic markers: a single `&` disappears, `&&` becomes `&`.
pub fn strip_mnemonic(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            if it.peek() == Some(&'&') {
                it.next();
                out.push('&');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Split `"Save\tCtrl+S"` into label and shortcut, removing mnemonics.
pub fn split_label(text: &str) -> (String, Option<String>) {
    match text.split_once('\t') {
        Some((l, k)) => {
            let k = k.trim();
            (
                strip_mnemonic(l).trim().to_owned(),
                (!k.is_empty()).then(|| k.to_owned()),
            )
        }
        None => (strip_mnemonic(text).trim().to_owned(), None),
    }
}

/// Merge runs of separators and drop leading and trailing ones.
pub fn tidy_separators(items: Vec<MenuItem>) -> Vec<MenuItem> {
    let mut out: Vec<MenuItem> = Vec::with_capacity(items.len());
    for it in items {
        if it == MenuItem::Separator && matches!(out.last(), None | Some(MenuItem::Separator)) {
            continue;
        }
        out.push(it);
    }
    while out.last() == Some(&MenuItem::Separator) {
        out.pop();
    }
    out
}

fn convert_level(raw: &[RawItem], depth: usize) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for r in raw {
        match r.kind {
            RawKind::Separator => out.push(MenuItem::Separator),
            RawKind::OwnerDraw => {}
            RawKind::String => {
                let (label, shortcut) = split_label(&r.text);
                if label.is_empty() {
                    continue;
                }
                match &r.submenu {
                    Some(children) if depth == 0 => out.push(MenuItem::Submenu {
                        label,
                        enabled: !r.disabled,
                        children: tidy_separators(convert_level(children, depth + 1)),
                    }),
                    Some(children) => {
                        // Deeper levels are flattened, fenced by separators.
                        out.push(MenuItem::Separator);
                        out.extend(convert_level(children, depth + 1));
                        out.push(MenuItem::Separator);
                    }
                    None => out.push(MenuItem::Command {
                        label,
                        shortcut,
                        enabled: !r.disabled,
                        checked: r.checked,
                        item: r.item,
                    }),
                }
            }
        }
    }
    out
}

/// Convert the items of one top-level drop-down menu (MB-12).
pub fn convert_dropdown(raw: &[RawItem]) -> Vec<MenuItem> {
    tidy_separators(convert_level(raw, 0))
}

/// Whether a submenu still holds only its lazy-fill placeholder (MB-12: e.g. a single `*`).
pub fn is_placeholder(raw: &[RawItem]) -> bool {
    match raw {
        [] => true,
        [one] => {
            let t = strip_mnemonic(&one.text);
            let t = t.trim();
            one.kind != RawKind::Separator && (t.is_empty() || t == "*" || t == "...")
        }
        _ => false,
    }
}

/// A key combination for the generic menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Windows virtual-key code.
    pub vk: u16,
}

const fn ctrl(vk: u16) -> Keys {
    Keys {
        ctrl: true,
        shift: false,
        alt: false,
        vk,
    }
}
const fn ctrl_shift(vk: u16) -> Keys {
    Keys {
        ctrl: true,
        shift: true,
        alt: false,
        vk,
    }
}
const fn alt(vk: u16) -> Keys {
    Keys {
        ctrl: false,
        shift: false,
        alt: true,
        vk,
    }
}

const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_OEM_COMMA: u16 = 0xBC;

/// One generic command: a message id (localized by `mindoms-i18n`) and the Windows shortcut
/// sent to the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenericCommand {
    pub message_id: &'static str,
    pub keys: Keys,
}

/// A generic top-level menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenericMenu {
    pub title_id: &'static str,
    /// `None` entries are separators.
    pub items: &'static [Option<GenericCommand>],
}

macro_rules! cmd {
    ($id:literal, $k:expr) => {
        Some(GenericCommand {
            message_id: $id,
            keys: $k,
        })
    };
}

/// "File" for ordinary apps (MB-13).
pub const GENERIC_FILE: GenericMenu = GenericMenu {
    title_id: "menu-file",
    items: &[
        cmd!("menu-file-new-window", ctrl(b'N' as u16)),
        cmd!("menu-file-open", ctrl(b'O' as u16)),
        None,
        cmd!("menu-file-close-window", ctrl(b'W' as u16)),
        cmd!("menu-file-save", ctrl(b'S' as u16)),
        None,
        cmd!("menu-file-print", ctrl(b'P' as u16)),
    ],
};

/// "Edit" for ordinary apps (MB-13).
pub const GENERIC_EDIT: GenericMenu = GenericMenu {
    title_id: "menu-edit",
    items: &[
        cmd!("menu-edit-undo", ctrl(b'Z' as u16)),
        cmd!("menu-edit-redo", ctrl(b'Y' as u16)),
        None,
        cmd!("menu-edit-cut", ctrl(b'X' as u16)),
        cmd!("menu-edit-copy", ctrl(b'C' as u16)),
        cmd!("menu-edit-paste", ctrl(b'V' as u16)),
        cmd!("menu-edit-select-all", ctrl(b'A' as u16)),
        None,
        cmd!("menu-edit-find", ctrl(b'F' as u16)),
    ],
};

/// "View" for the file manager. Explorer's layout shortcuts: Ctrl+Shift+1 extra large icons,
/// 2 large icons, 5 list, 6 details.
pub const FILE_MANAGER_VIEW: GenericMenu = GenericMenu {
    title_id: "menu-view",
    items: &[
        cmd!("menu-view-icons", ctrl_shift(b'2' as u16)),
        cmd!("menu-view-list", ctrl_shift(b'6' as u16)),
        cmd!("menu-view-columns", ctrl_shift(b'5' as u16)),
        cmd!("menu-view-gallery", ctrl_shift(b'1' as u16)),
    ],
};

/// "Go" for the file manager.
pub const FILE_MANAGER_GO: GenericMenu = GenericMenu {
    title_id: "menu-go",
    items: &[
        cmd!("menu-go-back", alt(VK_LEFT)),
        cmd!("menu-go-forward", alt(VK_RIGHT)),
        cmd!("menu-go-enclosing", alt(VK_UP)),
        None,
        cmd!("menu-go-to-folder", ctrl(b'L' as u16)),
    ],
};

/// "Settings…" in the bold app menu sends Ctrl+Comma (MB-23).
pub const APP_SETTINGS_KEYS: Keys = ctrl(VK_OEM_COMMA);

/// Delay between focusing the app and sending a generic shortcut (MB-13).
pub const GENERIC_KEY_DELAY_MS: u64 = 30;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonics() {
        assert_eq!(strip_mnemonic("&File"), "File");
        assert_eq!(strip_mnemonic("Save && Exit"), "Save & Exit");
        assert_eq!(strip_mnemonic("A&&&B"), "A&B");
        assert_eq!(
            split_label("&Save\tCtrl+S"),
            ("Save".into(), Some("Ctrl+S".into()))
        );
        assert_eq!(split_label("文件(&F)"), ("文件(F)".into(), None));
    }

    // MB-12a.
    #[test]
    fn conversion_rules() {
        let mut disabled = RawItem::string("&Disabled", 3);
        disabled.disabled = true;
        let mut checked = RawItem::string("Word &Wrap", 4);
        checked.checked = true;
        let owner = RawItem {
            kind: RawKind::OwnerDraw,
            ..RawItem::string("x", 9)
        };
        let deep = RawItem {
            submenu: Some(vec![RawItem::string("Level 3", 31)]),
            ..RawItem::string("Deep", 0)
        };
        let sub = RawItem {
            submenu: Some(vec![RawItem::string("Level 2", 21), deep]),
            ..RawItem::string("&More", 0)
        };
        let raw = vec![
            RawItem::separator(),
            RawItem::string("Save && Exit\tCtrl+Q", 1),
            RawItem::separator(),
            RawItem::separator(),
            disabled,
            checked,
            owner,
            RawItem::string("", 7),
            sub,
            RawItem::separator(),
        ];
        let items = convert_dropdown(&raw);
        assert_eq!(items.len(), 5, "{items:#?}");
        match &items[0] {
            MenuItem::Command {
                label, shortcut, ..
            } => {
                assert_eq!(label, "Save & Exit");
                assert_eq!(shortcut.as_deref(), Some("Ctrl+Q"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(items[1], MenuItem::Separator);
        assert!(matches!(
            &items[2],
            MenuItem::Command { enabled: false, .. }
        ));
        assert!(
            matches!(&items[3], MenuItem::Command { checked: true, label, .. } if label == "Word Wrap")
        );
        match &items[4] {
            MenuItem::Submenu {
                label, children, ..
            } => {
                assert_eq!(label, "More");
                // Level 2, then the flattened level 3 (separator before, trailing one trimmed).
                assert_eq!(children.len(), 3, "{children:#?}");
                assert!(children
                    .iter()
                    .all(|c| !matches!(c, MenuItem::Submenu { .. })));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn placeholders() {
        assert!(is_placeholder(&[RawItem::string("*", 0)]));
        assert!(is_placeholder(&[]));
        assert!(!is_placeholder(&[RawItem::string("Open", 1)]));
    }

    #[test]
    fn generic_tables_have_ids() {
        for m in [
            GENERIC_FILE,
            GENERIC_EDIT,
            FILE_MANAGER_VIEW,
            FILE_MANAGER_GO,
        ] {
            assert!(m.title_id.starts_with("menu-"));
            assert!(m
                .items
                .iter()
                .flatten()
                .all(|c| c.message_id.starts_with("menu-")));
        }
    }
}

//! The foreground app and its menus (MB-10 to MB-15).

use mindoms_common::apps;
use mindoms_common::win::hwnd_id;
use mindoms_common::windows_info::{
    app_id_of, class_name, exe_of, is_desktop_or_taskbar, is_mindoms_process, is_shell_window,
    is_window, pid_of, root_owner,
};
use mindoms_core::apps::identity::AppId;
use mindoms_core::menu::{
    convert_dropdown, is_placeholder, strip_mnemonic, GenericMenu, ItemRef, MenuItem, RawItem,
    RawKind, FILE_MANAGER_GO, FILE_MANAGER_VIEW, GENERIC_EDIT, GENERIC_FILE,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMenu, GetMenuInfo, GetMenuItemCount, GetMenuItemInfoW, IsMenu,
    PostMessageW, SendMessageTimeoutW, HMENU, MENUINFO, MENUITEMINFOW, MFS_CHECKED, MFS_DISABLED,
    MFT_OWNERDRAW, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU,
    MIM_STYLE, MNS_NOTIFYBYPOS, SMTO_ABORTIFHUNG, WM_COMMAND, WM_ENTERMENULOOP, WM_EXITMENULOOP,
    WM_INITMENU, WM_INITMENUPOPUP, WM_MENUCOMMAND, WM_MENUSELECT, WM_UNINITMENUPOPUP,
};

/// Where the foreground app's menus come from (MB-11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuSource {
    /// The window's own Win32 menu bar.
    Win32(u64),
    /// Mindoms's generic menus (MB-13).
    Generic { file_manager: bool },
}

/// The app shown in the menu bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundApp {
    pub window: u64,
    pub id: AppId,
    pub name: String,
    pub source: MenuSource,
    /// Top-level menu titles after the bold app name (without the Window and Help menus for
    /// Win32 menus, which bring their own).
    pub titles: Vec<String>,
}

/// One top-level menu of the generic set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenericTitle {
    Table(&'static GenericMenu),
    Window,
    Help,
}

pub fn generic_titles(file_manager: bool) -> Vec<GenericTitle> {
    let mut v = vec![
        GenericTitle::Table(&GENERIC_FILE),
        GenericTitle::Table(&GENERIC_EDIT),
    ];
    if file_manager {
        v.push(GenericTitle::Table(&FILE_MANAGER_VIEW));
        v.push(GenericTitle::Table(&FILE_MANAGER_GO));
    }
    v.push(GenericTitle::Window);
    v.push(GenericTitle::Help);
    v
}

fn hmenu(id: u64) -> HMENU {
    HMENU(id as usize as *mut core::ffi::c_void)
}

fn menu_id(h: HMENU) -> u64 {
    h.0 as usize as u64
}

fn item_count(m: HMENU) -> u32 {
    // SAFETY: invalid menus return -1.
    u32::try_from(unsafe { GetMenuItemCount(Some(m)) }).unwrap_or(0)
}

/// Read one menu level (and its submenus, which `convert_dropdown` flattens).
pub fn read_menu(m: HMENU, depth: u32) -> Vec<RawItem> {
    let mut out = Vec::new();
    for pos in 0..item_count(m) {
        let mut buf = [0u16; 512];
        let mut info = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING,
            dwTypeData: windows::core::PWSTR(buf.as_mut_ptr()),
            cch: buf.len() as u32 - 1,
            ..Default::default()
        };
        // SAFETY: `info` describes `buf`.
        if unsafe { GetMenuItemInfoW(m, pos, true, &mut info) }.is_err() {
            continue;
        }
        let text = String::from_utf16_lossy(&buf[..info.cch.min(511) as usize]);
        let kind = if info.fType.0 & MFT_SEPARATOR.0 != 0 {
            RawKind::Separator
        } else if info.fType.0 & MFT_OWNERDRAW.0 != 0 {
            RawKind::OwnerDraw
        } else {
            RawKind::String
        };
        let submenu =
            (!info.hSubMenu.is_invalid() && depth < 4).then(|| read_menu(info.hSubMenu, depth + 1));
        out.push(RawItem {
            kind,
            text,
            disabled: info.fState.0 & MFS_DISABLED.0 != 0,
            checked: info.fState.0 & MFS_CHECKED.0 != 0,
            item: ItemRef {
                menu: menu_id(m),
                position: pos,
                command_id: info.wID,
            },
            submenu,
        });
    }
    out
}

/// Titles of a Win32 menu bar.
fn top_titles(m: HMENU) -> Vec<String> {
    read_menu_shallow(m)
        .into_iter()
        .filter(|i| i.kind == RawKind::String && !i.text.trim().is_empty())
        .map(|i| strip_mnemonic(&i.text))
        .collect()
}

fn read_menu_shallow(m: HMENU) -> Vec<RawItem> {
    let mut out = Vec::new();
    for pos in 0..item_count(m) {
        let mut buf = [0u16; 256];
        let mut info = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING,
            dwTypeData: windows::core::PWSTR(buf.as_mut_ptr()),
            cch: buf.len() as u32 - 1,
            ..Default::default()
        };
        // SAFETY: `info` describes `buf`.
        if unsafe { GetMenuItemInfoW(m, pos, true, &mut info) }.is_err() {
            continue;
        }
        out.push(RawItem {
            kind: if info.fType.0 & MFT_SEPARATOR.0 != 0 {
                RawKind::Separator
            } else if info.fType.0 & MFT_OWNERDRAW.0 != 0 {
                RawKind::OwnerDraw
            } else {
                RawKind::String
            },
            text: String::from_utf16_lossy(&buf[..info.cch.min(255) as usize]),
            disabled: info.fState.0 & MFS_DISABLED.0 != 0,
            checked: info.fState.0 & MFS_CHECKED.0 != 0,
            item: ItemRef {
                menu: menu_id(m),
                position: pos,
                command_id: info.wID,
            },
            submenu: (!info.hSubMenu.is_invalid()).then(Vec::new),
        });
    }
    out
}

/// The submenu handle behind top-level title `index` (counting only titled string items).
fn top_submenu(m: HMENU, index: usize) -> Option<(u32, HMENU)> {
    let mut n = 0;
    for pos in 0..item_count(m) {
        let mut buf = [0u16; 256];
        let mut info = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_SUBMENU | MIIM_STRING,
            dwTypeData: windows::core::PWSTR(buf.as_mut_ptr()),
            cch: buf.len() as u32 - 1,
            ..Default::default()
        };
        // SAFETY: `info` describes `buf`.
        if unsafe { GetMenuItemInfoW(m, pos, true, &mut info) }.is_err() {
            continue;
        }
        let titled = info.fType.0 & (MFT_SEPARATOR.0 | MFT_OWNERDRAW.0) == 0
            && !String::from_utf16_lossy(&buf[..info.cch.min(255) as usize])
                .trim()
                .is_empty();
        if !titled {
            continue;
        }
        if n == index {
            return (!info.hSubMenu.is_invalid()).then_some((pos, info.hSubMenu));
        }
        n += 1;
    }
    None
}

fn send(h: HWND, msg: u32, w: usize, l: isize) {
    // SAFETY: bounded by 200 ms and "abort if hung" (MB-12).
    unsafe {
        let _ = SendMessageTimeoutW(h, msg, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, 200, None);
    }
}

/// Tell the app a menu is opening, then read it (MB-12).
pub fn open_win32_menu(window: u64, bar_menu: u64, index: usize) -> Option<Vec<MenuItem>> {
    let h = mindoms_common::win::hwnd_from_id(window);
    let bar = hmenu(bar_menu);
    // SAFETY: plain check.
    if !unsafe { IsMenu(bar) }.as_bool() {
        return None;
    }
    let (pos, sub) = top_submenu(bar, index)?;
    send(h, WM_ENTERMENULOOP, 0, 0);
    send(h, WM_INITMENU, bar.0 as usize, 0);
    send(h, WM_INITMENUPOPUP, sub.0 as usize, pos as isize);
    let mut raw = read_menu(sub, 0);
    // Lazily filled submenus: highlight, then re-read up to 12 × 15 ms.
    for item in raw.iter_mut() {
        if let Some(children) = &item.submenu {
            if children.is_empty() || is_placeholder(children) {
                let mut info = MENUITEMINFOW {
                    cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_SUBMENU,
                    ..Default::default()
                };
                // SAFETY: plain query.
                if unsafe { GetMenuItemInfoW(sub, item.item.position, true, &mut info) }.is_ok()
                    && !info.hSubMenu.is_invalid()
                {
                    let flags = 0x0010u32 /* MF_POPUP */ | 0x0080 /* MF_HILITE */;
                    send(
                        h,
                        WM_MENUSELECT,
                        (item.item.position as usize) | ((flags as usize) << 16),
                        sub.0 as isize,
                    );
                    send(
                        h,
                        WM_INITMENUPOPUP,
                        info.hSubMenu.0 as usize,
                        item.item.position as isize,
                    );
                    for _ in 0..12 {
                        let again = read_menu(info.hSubMenu, 1);
                        if !again.is_empty() && !is_placeholder(&again) {
                            item.submenu = Some(again);
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(15));
                    }
                }
            }
        }
    }
    Some(convert_dropdown(&raw))
}

/// Close the menu loop and, when an item was chosen, run it (MB-15).
pub fn finish_win32_menu(window: u64, chosen: Option<ItemRef>) {
    let h = mindoms_common::win::hwnd_from_id(window);
    send(h, WM_UNINITMENUPOPUP, 0, 0);
    send(h, WM_MENUSELECT, 0xFFFF << 16, 0);
    send(h, WM_EXITMENULOOP, 0, 0);
    let Some(item) = chosen else {
        return;
    };
    apps::bring_to_front(h);
    let m = hmenu(item.menu);
    let mut info = MENUINFO {
        cbSize: std::mem::size_of::<MENUINFO>() as u32,
        fMask: MIM_STYLE,
        ..Default::default()
    };
    // SAFETY: plain query on a menu handle; failure leaves the style empty.
    let by_pos =
        unsafe { GetMenuInfo(m, &mut info) }.is_ok() && info.dwStyle.0 & MNS_NOTIFYBYPOS.0 != 0;
    // SAFETY: posting never blocks.
    unsafe {
        let _ = if by_pos {
            PostMessageW(
                Some(h),
                WM_MENUCOMMAND,
                WPARAM(item.position as usize),
                LPARAM(m.0 as isize),
            )
        } else {
            PostMessageW(
                Some(h),
                WM_COMMAND,
                WPARAM(item.command_id as usize & 0xFFFF),
                LPARAM(0),
            )
        };
    }
}

/// Read the current foreground app (MB-10). Returns `None` to keep the previous one (a shell
/// window or nothing is in front).
pub fn read_foreground(
    file_manager_name: &str,
    generic_title: impl Fn(GenericTitle) -> String,
) -> Option<ForegroundApp> {
    // SAFETY: no arguments.
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() || !is_window(fg) {
        return None;
    }
    if is_shell_window(fg) || is_mindoms_process(pid_of(fg)) && !is_desktop_or_taskbar(fg) {
        return None;
    }
    let root = root_owner(fg);
    let explorer_desktop =
        is_desktop_or_taskbar(root) || matches!(class_name(root).as_str(), "Progman" | "WorkerW");
    let id = if explorer_desktop {
        AppId::FileManager
    } else {
        app_id_of(root)?
    };
    let exe = exe_of(root);
    let name = apps::display_name(&id, exe.as_deref(), file_manager_name);
    // SAFETY: GetMenu returns a null handle for windows without a menu bar.
    let menu = unsafe { GetMenu(root) };
    let win32 = !menu.is_invalid() && item_count(menu) > 0 && !explorer_desktop;
    let (source, titles) = if win32 {
        (MenuSource::Win32(menu_id(menu)), top_titles(menu))
    } else {
        let fm = id == AppId::FileManager;
        (
            MenuSource::Generic { file_manager: fm },
            generic_titles(fm).into_iter().map(&generic_title).collect(),
        )
    };
    Some(ForegroundApp {
        window: hwnd_id(root),
        id,
        name,
        source,
        titles,
    })
}

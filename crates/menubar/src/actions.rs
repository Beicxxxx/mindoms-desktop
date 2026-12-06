//! What menu items do: system commands (MB-20 to MB-22), the app menu (MB-23), generic and
//! Window menus (MB-13, MB-14), and sending shortcuts.

use std::path::PathBuf;

use mindoms_common::apps;
use mindoms_common::win::{hwnd_from_id, WideString};
use mindoms_common::windows_info::{is_maximized, is_minimized};
use mindoms_core::apps::identity::AppId;
use mindoms_core::menu::{ItemRef, Keys, GENERIC_KEY_DELAY_MS};
use mindoms_core::tray::IconKey;
use windows::Win32::Foundation::{HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, LockWorkStation, EWX_LOGOFF, EWX_REBOOT, EWX_SHUTDOWN, EXIT_WINDOWS_FLAGS,
    SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, ShowWindowAsync, IDOK, MB_DEFBUTTON1, MB_ICONQUESTION, MB_OKCANCEL,
    MB_SETFOREGROUND, MB_TOPMOST, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL,
};

/// System menu commands (MB-20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sys {
    About,
    AboutMindoms,
    Settings,
    Store,
    ForceQuit,
    Sleep,
    Restart,
    ShutDown,
    Lock,
    LogOut,
    RestartShell,
    Quit,
}

/// Every action a menu item can carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Sys(Sys),
    Recent(PathBuf),
    AppAbout(AppId, Option<String>),
    AppSettings(u64),
    AppHide(AppId),
    AppHideOthers(AppId),
    AppShowAll,
    AppQuit(AppId),
    /// Generic menu: focus the window, wait 30 ms, send the shortcut (MB-13).
    Keys(u64, Keys),
    Win32(u64, ItemRef),
    Minimize(u64),
    Zoom(u64),
    BringAllToFront(AppId),
    Focus(u64),
    HelpSearch,
    ClockSettings,
    /// Open a settings page or other URI.
    OpenUri(String),
    /// Set the output volume and/or mute (MB-29).
    Volume(Option<u8>, Option<bool>),
    TrayOpen(IconKey),
    TrayToggle {
        exe: String,
        id: String,
    },
    Nothing,
}

/// Open a URI, file or program with the shell.
pub fn shell_open(target: &str) {
    let op = WideString::new("open");
    let t = WideString::new(target);
    // SAFETY: valid strings; the call returns quickly (no wait for the target).
    unsafe {
        ShellExecuteW(
            None,
            op.as_pcwstr(),
            t.as_pcwstr(),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                ..Default::default()
            },
        },
    }
}

/// Press a key combination.
pub fn send_keys(k: Keys, win: bool) {
    let mut mods = Vec::new();
    if win {
        mods.push(VK_LWIN);
    }
    if k.ctrl {
        mods.push(VK_CONTROL);
    }
    if k.shift {
        mods.push(VK_SHIFT);
    }
    if k.alt {
        mods.push(VK_MENU);
    }
    let mut v: Vec<INPUT> = mods.iter().map(|&m| key_input(m, false)).collect();
    v.push(key_input(VIRTUAL_KEY(k.vk), false));
    v.push(key_input(VIRTUAL_KEY(k.vk), true));
    v.extend(mods.iter().rev().map(|&m| key_input(m, true)));
    // SAFETY: valid input array.
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}

fn focus_then_keys(window: u64, k: Keys) {
    apps::bring_to_front(hwnd_from_id(window));
    std::thread::sleep(std::time::Duration::from_millis(GENERIC_KEY_DELAY_MS));
    send_keys(k, false);
}

fn enable_shutdown_privilege() -> bool {
    // SAFETY: token handle closed by OwnedHandle; structures are valid for the calls.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return false;
        }
        let token = mindoms_common::win::OwnedHandle(token);
        let mut luid = LUID::default();
        let name = WideString::new("SeShutdownPrivilege");
        if LookupPrivilegeValueW(None, name.as_pcwstr(), &mut luid).is_err() {
            return false;
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        AdjustTokenPrivileges(token.0, false, Some(&tp), 0, None, None).is_ok()
    }
}

/// MB-21 confirmation. Returns true when the user chose the action.
pub fn confirm(title: &str, body: &str) -> bool {
    let t = WideString::new(title);
    let b = WideString::new(body);
    // SAFETY: valid strings; modal on this thread.
    unsafe {
        MessageBoxW(
            None,
            b.as_pcwstr(),
            t.as_pcwstr(),
            MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON1 | MB_TOPMOST | MB_SETFOREGROUND,
        ) == IDOK
    }
}

fn exit_windows(flags: EXIT_WINDOWS_FLAGS, needs_privilege: bool) {
    if needs_privilege && !enable_shutdown_privilege() {
        tracing::error!("cannot enable the shutdown privilege");
    }
    // SAFETY: plain system request; reason marked planned (MB-21).
    let r = unsafe { ExitWindowsEx(flags, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED) };
    if let Err(e) = r {
        tracing::error!("ExitWindowsEx failed: {e}");
    }
}

/// Text needed by confirmations, already localized.
pub struct ConfirmTexts {
    pub restart: (String, String),
    pub shutdown: (String, String),
    pub logout: (String, String),
    /// Title and body of the About Mindoms box.
    pub about: (String, String),
}

pub fn run_sys(s: &Sys, texts: &ConfirmTexts) {
    match s {
        Sys::About => shell_open("ms-settings:about"),
        Sys::AboutMindoms => {
            // vivo Sans licence: the app must credit the font and ship its licence; the
            // licence files sit next to the fonts (ASSETS.md).
            if confirm(&texts.about.0, &texts.about.1) {
                let dir = mindoms_ui::text::bundled_font_dir();
                shell_open(&dir.to_string_lossy());
            }
        }
        Sys::Settings => shell_open("ms-settings:"),
        Sys::Store => shell_open("ms-windows-store:"),
        Sys::ForceQuit => shell_open("taskmgr.exe"),
        Sys::Sleep => {
            // SAFETY: plain power request.
            unsafe {
                let _ = SetSuspendState(0, 0, 0);
            }
        }
        Sys::Restart => {
            if confirm(&texts.restart.0, &texts.restart.1) {
                exit_windows(EWX_REBOOT, true);
            }
        }
        Sys::ShutDown => {
            if confirm(&texts.shutdown.0, &texts.shutdown.1) {
                exit_windows(EWX_SHUTDOWN, true);
            }
        }
        Sys::LogOut => {
            if confirm(&texts.logout.0, &texts.logout.1) {
                exit_windows(EWX_LOGOFF, false);
            }
        }
        Sys::Lock => {
            // SAFETY: plain system request.
            unsafe {
                let _ = LockWorkStation();
            }
        }
        Sys::RestartShell => {
            mindoms_common::ipc::send(
                mindoms_common::ipc::SHELL_CLASS,
                &mindoms_core::ipc::Message::RestartShell,
                1000,
            );
        }
        Sys::Quit => {
            mindoms_common::ipc::send(
                mindoms_common::ipc::SHELL_CLASS,
                &mindoms_core::ipc::Message::Quit,
                1000,
            );
        }
    }
}

/// Run an action that does not need the menu bar's own state.
pub fn run(a: &Action, texts: &ConfirmTexts) {
    match a {
        Action::Sys(s) => run_sys(s, texts),
        Action::Recent(p) => shell_open(&p.to_string_lossy()),
        Action::OpenUri(u) => shell_open(u),
        Action::Volume(p, m) => {
            let (p, m) = (*p, *m);
            std::thread::spawn(move || {
                // SAFETY: first COM call on this thread.
                let _ = unsafe {
                    windows::Win32::System::Com::CoInitializeEx(
                        None,
                        windows::Win32::System::Com::COINIT_MULTITHREADED,
                    )
                };
                crate::probe::set_volume(p, m);
            });
        }
        Action::AppAbout(_, exe) => {
            // "About": the executable's Properties dialog.
            if let Some(exe) = exe {
                let op = WideString::new("properties");
                let t = WideString::new(exe);
                // SAFETY: valid strings.
                unsafe {
                    ShellExecuteW(
                        None,
                        op.as_pcwstr(),
                        t.as_pcwstr(),
                        None,
                        None,
                        SW_SHOWNORMAL,
                    );
                }
            }
        }
        Action::AppSettings(w) => focus_then_keys(*w, mindoms_core::menu::APP_SETTINGS_KEYS),
        Action::AppHide(id) => apps::hide(id),
        Action::AppHideOthers(id) => apps::hide_others(id),
        Action::AppShowAll => apps::show_all(),
        Action::AppQuit(id) => apps::quit(id),
        Action::Keys(w, k) => focus_then_keys(*w, *k),
        Action::Win32(w, item) => crate::appmenu::finish_win32_menu(*w, Some(*item)),
        Action::Minimize(w) => {
            // SAFETY: async show.
            unsafe {
                let _ = ShowWindowAsync(hwnd_from_id(*w), SW_MINIMIZE);
            }
        }
        Action::Zoom(w) => {
            let h = hwnd_from_id(*w);
            let cmd = if is_maximized(h) {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            };
            // SAFETY: async show.
            unsafe {
                let _ = ShowWindowAsync(h, cmd);
            }
        }
        Action::BringAllToFront(id) => {
            let _ = apps::activate(id);
        }
        Action::Focus(w) => {
            let h = hwnd_from_id(*w);
            if is_minimized(h) {
                // SAFETY: async show.
                unsafe {
                    let _ = ShowWindowAsync(h, SW_RESTORE);
                }
            }
            apps::bring_to_front(h);
        }
        Action::HelpSearch => shell_open("https://github.com/Beicxxxx/mindoms-desktop"),
        Action::ClockSettings => shell_open("ms-settings:dateandtime"),
        Action::TrayOpen(_) | Action::TrayToggle { .. } | Action::Nothing => {}
    }
}

/// The user's "Recent" shortcuts, newest first, at most 10 (MB-22).
pub fn recent_items() -> Vec<(String, PathBuf)> {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let dir = PathBuf::from(appdata).join(r"Microsoft\Windows\Recent");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    v.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    v.into_iter()
        .take(10)
        .map(|(_, p)| {
            let name = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            (name, p)
        })
        .collect()
}

/// Open Windows Search (the menu bar's search item).
pub fn open_search() {
    send_keys(
        Keys {
            ctrl: false,
            shift: false,
            alt: false,
            vk: b'S' as u16,
        },
        true,
    );
}

/// Open Windows Quick Settings (the menu bar's control centre item).
pub fn open_quick_settings() {
    send_keys(
        Keys {
            ctrl: false,
            shift: false,
            alt: false,
            vk: b'A' as u16,
        },
        true,
    );
}

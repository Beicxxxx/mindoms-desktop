//! Pop-up menus shown from the menu bar and the Dock (MB-16, DK-27, COM-20).
//!
//! M1 uses the system's pop-up menus. A pop-up needs a foreground owner window, or clicking
//! outside will not close it; that owner is shown only while a menu is open and hidden right
//! after, and the foreground then goes back to the app that had it (COM-20).

use std::cell::{Cell, RefCell};

use mindoms_common::msgloop;
use mindoms_common::win::WideString;
use mindoms_common::windows_info::{is_shell_window, is_visible, is_window};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyMenu, EndMenu, GetCursorPos,
    GetForegroundWindow, KillTimer, PostMessageW, SetForegroundWindow, SetLayeredWindowAttributes,
    SetTimer, SetWindowPos, ShowWindow, TrackPopupMenuEx, HMENU, HWND_TOPMOST, LWA_ALPHA,
    MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE, TPM_BOTTOMALIGN, TPM_CENTERALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTALIGN,
    TPM_RIGHTBUTTON, TPM_TOPALIGN, TPM_VCENTERALIGN, WM_ENTERIDLE, WM_NULL, WM_TIMER,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// Menu host class; each process registers its own copy.
const HOST_CLASS: &str = "Mindoms.MenuHost";
const TIMER_BEAT: usize = 1;

/// One entry of a pop-up menu. `A` is the caller's action type.
#[derive(Debug, Clone)]
pub enum Entry<A> {
    Separator,
    Item {
        text: String,
        shortcut: Option<String>,
        enabled: bool,
        checked: bool,
        action: A,
    },
    Submenu {
        text: String,
        enabled: bool,
        children: Vec<Entry<A>>,
    },
}

impl<A> Entry<A> {
    pub fn item(text: impl Into<String>, action: A) -> Self {
        Entry::Item {
            text: text.into(),
            shortcut: None,
            enabled: true,
            checked: false,
            action,
        }
    }

    pub fn disabled(text: impl Into<String>, action: A) -> Self {
        Entry::Item {
            text: text.into(),
            shortcut: None,
            enabled: false,
            checked: false,
            action,
        }
    }
}

/// Where the menu sits relative to the anchor point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// Top-left corner at the point (menu bar menus).
    TopLeft,
    /// Bottom edge at the point, centred horizontally (Dock at the bottom, DK-27).
    BottomCenter,
    /// Left edge at the point, centred vertically (Dock on the left).
    LeftMiddle,
    /// Right edge at the point, centred vertically (Dock on the right).
    RightMiddle,
}

/// Result of [`track`].
pub struct Outcome<A> {
    pub chosen: Option<A>,
    /// The pointer moved onto another menu title while this menu was open (MB-16): open that
    /// one next.
    pub switch_to: Option<usize>,
}

/// Maps the pointer to another menu title while a menu is open.
type Probe = Box<dyn Fn(POINT) -> Option<usize>>;

thread_local! {
    static HOST: Cell<Option<HWND>> = const { Cell::new(None) };
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
    static SWITCH: Cell<Option<usize>> = const { Cell::new(None) };
    static BEAT: Cell<Option<fn()>> = const { Cell::new(None) };
}

unsafe extern "system" fn host_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ENTERIDLE => {
            let mut pt = POINT::default();
            // SAFETY: valid out pointer.
            let _ = unsafe { GetCursorPos(&mut pt) };
            let hit = PROBE.with(|p| p.borrow().as_ref().and_then(|f| f(pt)));
            if let Some(i) = hit {
                SWITCH.with(|s| s.set(Some(i)));
                // SAFETY: ends the menu loop of this thread.
                unsafe {
                    let _ = EndMenu();
                }
            }
            LRESULT(0)
        }
        WM_TIMER if w.0 == TIMER_BEAT => {
            // The menu's modal loop replaces ours; keep the heartbeat going (SUP-21).
            if let Some(f) = BEAT.with(Cell::get) {
                f();
            }
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { msgloop::default_proc(h, m, w, l) },
    }
}

/// Create the hidden owner window once. `beat` keeps the heartbeat alive while a menu is open.
pub fn init(beat: fn()) -> windows::core::Result<()> {
    msgloop::register_class(HOST_CLASS, Some(host_proc));
    let name = WideString::new(HOST_CLASS);
    // SAFETY: registered class; strings outlive the call.
    let h = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            name.as_pcwstr(),
            name.as_pcwstr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(msgloop::instance()),
            None,
        )?
    };
    // SAFETY: fully transparent layered window: it can be foreground without being seen.
    unsafe {
        SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA)?;
    }
    HOST.with(|c| c.set(Some(h)));
    BEAT.with(|c| c.set(Some(beat)));
    Ok(())
}

fn build<A: Clone>(entries: &[Entry<A>], actions: &mut Vec<A>) -> windows::core::Result<HMENU> {
    // SAFETY: menu handles are owned until DestroyMenu on the root (which frees children).
    unsafe {
        let m = CreatePopupMenu()?;
        for e in entries {
            match e {
                Entry::Separator => {
                    AppendMenuW(m, MF_SEPARATOR, 0, None)?;
                }
                Entry::Item {
                    text,
                    shortcut,
                    enabled,
                    checked,
                    action,
                } => {
                    actions.push(action.clone());
                    let id = actions.len();
                    let label = match shortcut {
                        Some(s) => format!("{text}\t{s}"),
                        None => text.clone(),
                    };
                    let w = WideString::new(label.replace('&', "&&"));
                    let mut flags = MF_STRING;
                    if !enabled {
                        flags |= MF_GRAYED;
                    }
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(m, flags, id, w.as_pcwstr())?;
                }
                Entry::Submenu {
                    text,
                    enabled,
                    children,
                } => {
                    let sub = build(children, actions)?;
                    let w = WideString::new(text.replace('&', "&&"));
                    let mut flags = MF_POPUP;
                    if !enabled {
                        flags |= MF_GRAYED;
                    }
                    AppendMenuW(m, flags, sub.0 as usize, w.as_pcwstr())?;
                }
            }
        }
        Ok(m)
    }
}

/// Show a menu at screen point `(x, y)` and wait for the choice. `probe` maps the pointer to
/// another menu title index for hover switching (MB-16); pass `|_| None` for context menus.
pub fn track<A: Clone>(
    entries: &[Entry<A>],
    x: i32,
    y: i32,
    align: Align,
    probe: impl Fn(POINT) -> Option<usize> + 'static,
    restore_foreground: bool,
) -> Outcome<A> {
    let Some(host) = HOST.with(Cell::get) else {
        return Outcome {
            chosen: None,
            switch_to: None,
        };
    };
    let mut actions = Vec::new();
    let Ok(menu) = build(entries, &mut actions) else {
        return Outcome {
            chosen: None,
            switch_to: None,
        };
    };
    PROBE.with(|p| *p.borrow_mut() = Some(Box::new(probe)));
    SWITCH.with(|s| s.set(None));
    // SAFETY: plain window and menu calls on our own objects.
    let cmd = unsafe {
        let previous = GetForegroundWindow();
        let _ = SetWindowPos(
            host,
            Some(HWND_TOPMOST),
            x,
            y,
            1,
            1,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
        let _ = SetForegroundWindow(host);
        SetTimer(Some(host), TIMER_BEAT, 500, None);
        let placement = match align {
            Align::TopLeft => TPM_LEFTALIGN | TPM_TOPALIGN,
            Align::BottomCenter => TPM_CENTERALIGN | TPM_BOTTOMALIGN,
            Align::LeftMiddle => TPM_LEFTALIGN | TPM_VCENTERALIGN,
            Align::RightMiddle => TPM_RIGHTALIGN | TPM_VCENTERALIGN,
        };
        let cmd = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | placement).0,
            x,
            y,
            host,
            None,
        );
        let _ = KillTimer(Some(host), TIMER_BEAT);
        let _ = PostMessageW(Some(host), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = ShowWindow(host, SW_HIDE);
        let _ = DestroyMenu(menu);
        let switching = SWITCH.with(Cell::get).is_some();
        if restore_foreground
            && !switching
            && !previous.0.is_null()
            && previous != host
            && is_window(previous)
            && is_visible(previous)
        {
            let fg = GetForegroundWindow();
            if fg != previous && (fg.0.is_null() || fg == host || is_shell_window(fg)) {
                mindoms_common::apps::bring_to_front(previous);
            }
        }
        cmd.0
    };
    PROBE.with(|p| *p.borrow_mut() = None);
    let chosen = usize::try_from(cmd)
        .ok()
        .filter(|&c| c >= 1)
        .and_then(|c| actions.get(c - 1).cloned());
    Outcome {
        chosen,
        switch_to: SWITCH.with(Cell::get),
    }
}

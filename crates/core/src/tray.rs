//! Notification-area (tray) protocol and icon store (spec 03, TRY-10 … TRY-33).
//!
//! `Shell_NotifyIcon` finds the first window of class `Shell_TrayWnd` and sends it a
//! `WM_COPYDATA` message with `dwData = 1`. The payload is a signature, a command and a
//! `NOTIFYICONDATAW` with a fixed 32-bit layout (window and icon handles are 4 bytes), the same
//! for 32- and 64-bit senders. These layouts and constants are part of the public Windows
//! protocol.

use std::collections::HashMap;

/// `COPYDATASTRUCT::dwData` for notify-icon messages.
pub const COPYDATA_NOTIFYICON: usize = 1;

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETFOCUS: u32 = 3;
pub const NIM_SETVERSION: u32 = 4;

pub const NIF_MESSAGE: u32 = 0x01;
pub const NIF_ICON: u32 = 0x02;
pub const NIF_TIP: u32 = 0x04;
pub const NIF_STATE: u32 = 0x08;
pub const NIF_GUID: u32 = 0x20;

pub const NIS_HIDDEN: u32 = 0x01;

// Offsets inside the payload (after the 8-byte signature + command header).
const HDR: usize = 8;
const OFF_HWND: usize = 4;
const OFF_UID: usize = 8;
const OFF_FLAGS: usize = 12;
const OFF_CALLBACK: usize = 16;
const OFF_ICON: usize = 20;
const OFF_TIP: usize = 24;
const TIP_CHARS: usize = 128;
const OFF_STATE: usize = 280;
const OFF_STATE_MASK: usize = 284;
const OFF_VERSION: usize = 800;
const OFF_GUID: usize = 936;
/// Size of the 32-bit `NOTIFYICONDATAW` (Vista and later layout).
pub const NID32_SIZE: usize = 956;
/// Smallest payload accepted: everything before `szTip`.
pub const MIN_PAYLOAD: usize = HDR + OFF_TIP;

/// A decoded notify-icon message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyMessage {
    pub command: u32,
    pub hwnd: u32,
    pub uid: u32,
    pub flags: u32,
    pub callback_message: u32,
    /// Icon handle in the sender's handle space (global object, 32-bit value).
    pub icon: u32,
    pub tip: String,
    pub state: u32,
    pub state_mask: u32,
    pub version: u32,
    pub guid: [u8; 16],
}

fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// Decode a `WM_COPYDATA` payload. Returns `None` when it is too short. Bytes beyond what was
/// received read as zero (TRY-10).
pub fn decode(payload: &[u8]) -> Option<NotifyMessage> {
    if payload.len() < MIN_PAYLOAD {
        return None;
    }
    let mut buf = vec![0u8; HDR + NID32_SIZE];
    let n = payload.len().min(buf.len());
    buf[..n].copy_from_slice(&payload[..n]);
    let nid = &buf[HDR..];
    let tip_units: Vec<u16> = (0..TIP_CHARS)
        .map(|i| u16::from_le_bytes([nid[OFF_TIP + 2 * i], nid[OFF_TIP + 2 * i + 1]]))
        .take_while(|&u| u != 0)
        .collect();
    let mut guid = [0u8; 16];
    guid.copy_from_slice(&nid[OFF_GUID..OFF_GUID + 16]);
    Some(NotifyMessage {
        command: u32_at(&buf, 4),
        hwnd: u32_at(nid, OFF_HWND),
        uid: u32_at(nid, OFF_UID),
        flags: u32_at(nid, OFF_FLAGS),
        callback_message: u32_at(nid, OFF_CALLBACK),
        icon: u32_at(nid, OFF_ICON),
        tip: String::from_utf16_lossy(&tip_units),
        state: u32_at(nid, OFF_STATE),
        state_mask: u32_at(nid, OFF_STATE_MASK),
        version: u32_at(nid, OFF_VERSION),
        guid,
    })
}

/// Identity of a tray icon: its GUID when one is given, otherwise (window, id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKey {
    Guid([u8; 16]),
    WindowUid(u32, u32),
}

impl IconKey {
    pub fn of(m: &NotifyMessage) -> IconKey {
        if m.flags & NIF_GUID != 0 && m.guid != [0; 16] {
            IconKey::Guid(m.guid)
        } else {
            IconKey::WindowUid(m.hwnd, m.uid)
        }
    }

    /// Key used for the "show in menu bar" preference (TRY-33): stable across tooltip changes.
    pub fn pref_id(&self) -> String {
        match self {
            IconKey::Guid(g) => format!(
                "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
                u32::from_le_bytes([g[0], g[1], g[2], g[3]]),
                u16::from_le_bytes([g[4], g[5]]),
                u16::from_le_bytes([g[6], g[7]]),
                g[8],
                g[9],
                g[10],
                g[11],
                g[12],
                g[13],
                g[14],
                g[15]
            ),
            IconKey::WindowUid(_, uid) => format!("uid:{uid}"),
        }
    }
}

/// One tray icon as Mindoms keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayIcon {
    pub key: IconKey,
    pub hwnd: u32,
    pub uid: u32,
    pub callback_message: u32,
    /// Mindoms's own copy of the icon (caller-managed handle), if any.
    pub icon_copy: Option<u64>,
    pub tip: String,
    pub hidden: bool,
    pub version: u32,
    /// Increases with every add; later icons sit further left (MB-24).
    pub added_seq: u64,
}

/// What the caller must do after [`TrayStore::apply`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ApplyOutcome {
    pub handled: bool,
    /// Copy this sender icon handle and pass the copy to [`TrayStore::set_icon_copy`].
    pub copy_icon: Option<(IconKey, u32)>,
    /// Destroy these icon copies (removed icons).
    pub destroy: Vec<u64>,
    /// The visible set changed; redraw.
    pub changed: bool,
}

#[derive(Debug, Default)]
pub struct TrayStore {
    icons: HashMap<IconKey, TrayIcon>,
    seq: u64,
}

impl TrayStore {
    /// Apply one decoded message (TRY-10).
    pub fn apply(&mut self, m: &NotifyMessage) -> ApplyOutcome {
        let key = IconKey::of(m);
        let mut out = ApplyOutcome::default();
        let exists = self.icons.contains_key(&key);
        match m.command {
            NIM_ADD | NIM_MODIFY => {
                if m.command == NIM_MODIFY && !exists {
                    return out;
                }
                if !exists {
                    self.seq += 1;
                    self.icons.insert(
                        key,
                        TrayIcon {
                            key,
                            hwnd: m.hwnd,
                            uid: m.uid,
                            callback_message: 0,
                            icon_copy: None,
                            tip: String::new(),
                            hidden: false,
                            version: 0,
                            added_seq: self.seq,
                        },
                    );
                }
                let icon = self.icons.get_mut(&key).expect("present");
                icon.hwnd = m.hwnd;
                icon.uid = m.uid;
                if m.flags & NIF_MESSAGE != 0 {
                    icon.callback_message = m.callback_message;
                }
                if m.flags & NIF_ICON != 0 {
                    out.copy_icon = Some((key, m.icon));
                }
                if m.flags & NIF_TIP != 0 {
                    icon.tip = m.tip.clone();
                }
                if m.flags & NIF_STATE != 0 && m.state_mask & NIS_HIDDEN != 0 {
                    icon.hidden = m.state & NIS_HIDDEN != 0;
                }
                out.handled = true;
                out.changed = true;
            }
            NIM_DELETE => {
                if let Some(old) = self.icons.remove(&key) {
                    out.destroy.extend(old.icon_copy);
                    out.handled = true;
                    out.changed = true;
                }
            }
            NIM_SETVERSION => {
                if let Some(icon) = self.icons.get_mut(&key) {
                    icon.version = m.version;
                    out.handled = true;
                }
            }
            NIM_SETFOCUS => out.handled = exists,
            _ => {}
        }
        out
    }

    /// Store the caller's icon copy; returns the previous copy to destroy.
    pub fn set_icon_copy(&mut self, key: IconKey, copy: Option<u64>) -> Option<u64> {
        match self.icons.get_mut(&key) {
            Some(i) => std::mem::replace(&mut i.icon_copy, copy),
            None => copy, // icon vanished meanwhile: destroy the new copy
        }
    }

    /// Remove icons whose window no longer exists (TRY-11 step 1, TRY-12). Returns icon copies
    /// to destroy.
    pub fn remove_dead(&mut self, window_alive: impl Fn(u32) -> bool) -> Vec<u64> {
        let dead: Vec<IconKey> = self
            .icons
            .values()
            .filter(|i| !window_alive(i.hwnd))
            .map(|i| i.key)
            .collect();
        dead.into_iter()
            .filter_map(|k| self.icons.remove(&k).and_then(|i| i.icon_copy))
            .collect()
    }

    pub fn get(&self, key: &IconKey) -> Option<&TrayIcon> {
        self.icons.get(key)
    }

    /// Visible icons, oldest first. The menu bar places them right to left, so the newest sits
    /// furthest left (MB-24).
    pub fn visible(&self) -> Vec<&TrayIcon> {
        let mut v: Vec<&TrayIcon> = self.icons.values().filter(|i| !i.hidden).collect();
        v.sort_by_key(|i| i.added_seq);
        v
    }

    pub fn len(&self) -> usize {
        self.icons.len()
    }

    pub fn is_empty(&self) -> bool {
        self.icons.is_empty()
    }

    /// Remove everything; returns icon copies to destroy.
    pub fn clear(&mut self) -> Vec<u64> {
        self.icons
            .drain()
            .filter_map(|(_, i)| i.icon_copy)
            .collect()
    }
}

pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
/// `NIN_SELECT` (`WM_USER + 0`).
pub const NIN_SELECT: u32 = 0x0400;

/// A click on a tray icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    LeftDouble,
    Right,
}

/// One message to post to the icon's window: (callback message, wParam, lParam).
pub type Posted = (u32, usize, isize);

fn make_long(lo: u32, hi: u32) -> u32 {
    (lo & 0xFFFF) | ((hi & 0xFFFF) << 16)
}

/// Messages to post for a click at screen point `(x, y)` (TRY-11 steps 3–5).
pub fn click_messages(icon: &TrayIcon, click: Click, x: i32, y: i32) -> Vec<Posted> {
    let events: Vec<u32> = match click {
        Click::Left => {
            let mut e = vec![WM_LBUTTONDOWN, WM_LBUTTONUP];
            if icon.version >= 3 {
                e.push(NIN_SELECT);
            }
            e
        }
        Click::LeftDouble => vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        Click::Right => {
            let mut e = vec![WM_RBUTTONDOWN, WM_RBUTTONUP];
            if icon.version >= 3 {
                e.push(WM_CONTEXTMENU);
            }
            e
        }
    };
    events
        .into_iter()
        .map(|ev| {
            if icon.version >= 4 {
                let wp = make_long(x as u32, y as u32) as usize;
                let lp = make_long(ev, icon.uid) as i32 as isize;
                (icon.callback_message, wp, lp)
            } else {
                (icon.callback_message, icon.uid as usize, ev as isize)
            }
        })
        .collect()
}

/// Display name for the overflow list (TRY-30): the first line of the tooltip, cut at a colon,
/// trailing spaces removed; the program name when that is empty (never "untitled").
pub fn display_name(tip: &str, program_name: &str) -> String {
    let first = tip.lines().next().unwrap_or("");
    let cut = first.split([':', '：']).next().unwrap_or("").trim_end();
    if cut.trim().is_empty() {
        program_name.to_owned()
    } else {
        cut.trim_start().to_owned()
    }
}

/// Tracks left-click timing to turn a second quick click into a double click (TRY-11 step 5).
#[derive(Debug, Default)]
pub struct DoubleClickTracker {
    last: Option<(IconKey, u64)>,
}

impl DoubleClickTracker {
    pub fn left_click(&mut self, key: IconKey, now_ms: u64, double_click_ms: u64) -> Click {
        match self.last {
            Some((k, t)) if k == key && now_ms.saturating_sub(t) < double_click_ms => {
                self.last = None;
                Click::LeftDouble
            }
            _ => {
                self.last = Some((key, now_ms));
                Click::Left
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(cmd: u32, hwnd: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; HDR + NID32_SIZE];
        b[0..4].copy_from_slice(&0x3475_3423u32.to_le_bytes());
        b[4..8].copy_from_slice(&cmd.to_le_bytes());
        let n = HDR;
        b[n..n + 4].copy_from_slice(&(NID32_SIZE as u32).to_le_bytes());
        b[n + OFF_HWND..n + OFF_HWND + 4].copy_from_slice(&hwnd.to_le_bytes());
        b[n + OFF_UID..n + OFF_UID + 4].copy_from_slice(&uid.to_le_bytes());
        b[n + OFF_FLAGS..n + OFF_FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
        b[n + OFF_CALLBACK..n + OFF_CALLBACK + 4].copy_from_slice(&0x8001u32.to_le_bytes());
        b[n + OFF_ICON..n + OFF_ICON + 4].copy_from_slice(&0xABCDu32.to_le_bytes());
        for (i, u) in tip.encode_utf16().enumerate() {
            b[n + OFF_TIP + 2 * i..n + OFF_TIP + 2 * i + 2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }

    #[test]
    fn decodes_and_rejects_short() {
        let p = payload(
            NIM_ADD,
            0x10,
            7,
            NIF_MESSAGE | NIF_ICON | NIF_TIP,
            "Discord",
        );
        let m = decode(&p).unwrap();
        assert_eq!((m.command, m.hwnd, m.uid), (NIM_ADD, 0x10, 7));
        assert_eq!(m.tip, "Discord");
        assert_eq!(m.icon, 0xABCD);
        assert!(decode(&p[..MIN_PAYLOAD - 1]).is_none());
        // Truncated before szTip ends: still decodes, missing bytes are zero.
        let m = decode(&p[..MIN_PAYLOAD + 4]).unwrap();
        assert_eq!(m.tip, "Di");
    }

    // TRY-10a sequence.
    #[test]
    fn add_modify_hide_delete() {
        let mut s = TrayStore::default();
        let add = decode(&payload(
            NIM_ADD,
            1,
            1,
            NIF_MESSAGE | NIF_ICON | NIF_TIP,
            "A",
        ))
        .unwrap();
        let o = s.apply(&add);
        assert!(o.handled && o.changed);
        assert_eq!(o.copy_icon, Some((IconKey::WindowUid(1, 1), 0xABCD)));
        assert_eq!(s.set_icon_copy(IconKey::WindowUid(1, 1), Some(100)), None);

        let tip = decode(&payload(NIM_MODIFY, 1, 1, NIF_TIP, "B")).unwrap();
        s.apply(&tip);
        assert_eq!(s.get(&IconKey::WindowUid(1, 1)).unwrap().tip, "B");

        let mut hide = decode(&payload(NIM_MODIFY, 1, 1, NIF_STATE, "")).unwrap();
        hide.state = NIS_HIDDEN;
        hide.state_mask = NIS_HIDDEN;
        s.apply(&hide);
        assert!(s.visible().is_empty());
        // Tip unchanged because NIF_TIP was not set.
        assert_eq!(s.get(&IconKey::WindowUid(1, 1)).unwrap().tip, "B");

        let del = decode(&payload(NIM_DELETE, 1, 1, 0, "")).unwrap();
        let o = s.apply(&del);
        assert_eq!(o.destroy, vec![100]);
        assert!(s.is_empty());
    }

    #[test]
    fn modify_or_delete_unknown_fails_and_add_existing_modifies() {
        let mut s = TrayStore::default();
        let m = decode(&payload(NIM_MODIFY, 1, 1, NIF_TIP, "x")).unwrap();
        assert!(!s.apply(&m).handled);
        let a = decode(&payload(NIM_ADD, 1, 1, NIF_TIP, "x")).unwrap();
        s.apply(&a);
        let a2 = decode(&payload(NIM_ADD, 1, 1, NIF_TIP, "y")).unwrap();
        assert!(s.apply(&a2).handled);
        assert_eq!(s.len(), 1);
        assert_eq!(s.get(&IconKey::WindowUid(1, 1)).unwrap().tip, "y");
    }

    #[test]
    fn oldest_first_and_dead_cleanup() {
        let mut s = TrayStore::default();
        for h in 1..=3 {
            s.apply(&decode(&payload(NIM_ADD, h, 0, NIF_TIP, "")).unwrap());
        }
        let order: Vec<u32> = s.visible().iter().map(|i| i.hwnd).collect();
        assert_eq!(order, [1, 2, 3]);
        s.remove_dead(|h| h != 2);
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn click_parameters_by_version() {
        let mut icon = TrayIcon {
            key: IconKey::WindowUid(1, 5),
            hwnd: 1,
            uid: 5,
            callback_message: 0x8001,
            icon_copy: None,
            tip: String::new(),
            hidden: false,
            version: 4,
            added_seq: 1,
        };
        let m = click_messages(&icon, Click::Right, 100, 24);
        assert_eq!(m.len(), 3);
        assert_eq!(
            m[0],
            (
                0x8001,
                (24 << 16) | 100,
                ((5 << 16) | WM_RBUTTONDOWN) as isize
            )
        );
        assert_eq!(m[2].2 & 0xFFFF, WM_CONTEXTMENU as isize);
        icon.version = 0;
        let m = click_messages(&icon, Click::Left, 0, 0);
        assert_eq!(
            m,
            vec![
                (0x8001, 5, WM_LBUTTONDOWN as isize),
                (0x8001, 5, WM_LBUTTONUP as isize)
            ]
        );
    }

    // TRY-30a.
    #[test]
    fn names() {
        assert_eq!(display_name("Discord", "Discord.exe"), "Discord");
        assert_eq!(display_name("音量: 50%", "x"), "音量");
        assert_eq!(display_name("网络：已连接\n更多", "x"), "网络");
        assert_eq!(display_name("", "Claude"), "Claude");
        assert_eq!(display_name("   ", "Claude"), "Claude");
    }

    #[test]
    fn double_click_detection() {
        let mut t = DoubleClickTracker::default();
        let k = IconKey::WindowUid(1, 1);
        assert_eq!(t.left_click(k, 0, 500), Click::Left);
        assert_eq!(t.left_click(k, 300, 500), Click::LeftDouble);
        assert_eq!(t.left_click(k, 400, 500), Click::Left);
        assert_eq!(
            t.left_click(IconKey::WindowUid(2, 1), 450, 500),
            Click::Left
        );
    }

    #[test]
    fn guid_pref_id() {
        let k = IconKey::Guid([
            0x78, 0x56, 0x34, 0x12, 0x34, 0x12, 0x78, 0x56, 1, 2, 3, 4, 5, 6, 7, 8,
        ]);
        assert_eq!(k.pref_id(), "{12345678-1234-5678-0102-030405060708}");
        assert_eq!(IconKey::WindowUid(9, 3).pref_id(), "uid:3");
    }
}

/// Monochrome mask for a tray icon (MB-24). `on_black` and `on_white` are the icon drawn on a
/// black and on a white background, 4 bytes per pixel (B, G, R, X). Returns one alpha byte per
/// pixel: the shape's coverage, and, when the icon has light and dark detail inside, its
/// brightness mapped to alpha (darker = stronger) so the pattern survives; otherwise only the
/// outline is kept.
pub fn mono_mask(on_black: &[u8], on_white: &[u8]) -> Vec<u8> {
    let n = on_black.len().min(on_white.len()) / 4;
    let mut alpha = Vec::with_capacity(n);
    let mut lum = Vec::with_capacity(n);
    for i in 0..n {
        let b = &on_black[i * 4..i * 4 + 3];
        let w = &on_white[i * 4..i * 4 + 3];
        // Coverage from the difference between the two backgrounds, averaged over channels.
        let diff: f32 = (0..3)
            .map(|c| (w[c] as f32 - b[c] as f32).max(0.0))
            .sum::<f32>()
            / 3.0;
        let a = (1.0 - diff / 255.0).clamp(0.0, 1.0);
        // Un-premultiplied colour, from the drawing on black.
        let l = if a > 0.0 {
            let r = b[2] as f32 / a;
            let g = b[1] as f32 / a;
            let bl = b[0] as f32 / a;
            ((0.2126 * r + 0.7152 * g + 0.0722 * bl) / 255.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        alpha.push(a);
        lum.push(l);
    }
    let solid: Vec<f32> = (0..n).filter(|&i| alpha[i] > 0.5).map(|i| lum[i]).collect();
    let (lo, hi) = solid
        .iter()
        .fold((1.0f32, 0.0f32), |(lo, hi), &l| (lo.min(l), hi.max(l)));
    let detail = !solid.is_empty() && hi - lo > 0.35;
    (0..n)
        .map(|i| {
            let a = alpha[i];
            let v = if detail {
                let t = ((lum[i] - lo) / (hi - lo)).clamp(0.0, 1.0);
                a * (0.35 + 0.65 * (1.0 - t))
            } else {
                a
            };
            (v * 255.0).round() as u8
        })
        .collect()
}

#[cfg(test)]
mod mono_tests {
    use super::mono_mask;

    fn px(v: u8) -> [u8; 4] {
        [v, v, v, 0]
    }

    #[test]
    fn transparent_and_opaque() {
        // Pixel 0 transparent (black on black, white on white); pixel 1 opaque mid-grey.
        let black: Vec<u8> = [px(0), px(128)].concat();
        let white: Vec<u8> = [px(255), px(128)].concat();
        let m = mono_mask(&black, &white);
        assert_eq!(m[0], 0);
        assert_eq!(m[1], 255);
    }

    #[test]
    fn detail_maps_brightness() {
        // Opaque white and opaque black pixels: detail, black stronger than white.
        let black: Vec<u8> = [px(255), px(0)].concat();
        let white: Vec<u8> = [px(255), px(0)].concat();
        let m = mono_mask(&black, &white);
        assert!(m[1] > m[0]);
        assert!(m[0] > 0);
    }

    #[test]
    fn flat_icon_keeps_outline() {
        let black: Vec<u8> = [px(200), px(200), px(0)].concat();
        let white: Vec<u8> = [px(200), px(200), px(255)].concat();
        let m = mono_mask(&black, &white);
        assert_eq!(m, vec![255, 255, 0]);
    }
}

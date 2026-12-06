//! Messages between the supervisor and the component processes.
//!
//! Each component connects to the supervisor's named pipe and exchanges one message per line.
//! The format is plain text so it can be read in logs: a verb followed by space-separated
//! arguments, each percent-encoded (`%`, space, CR and LF are escaped).

use crate::geometry::Edge;

/// Name of the supervisor's pipe for the current session (`\\.\pipe\` prefix added by caller).
pub fn pipe_name(session_id: u32) -> String {
    format!("Mindoms.Shell.{session_id}")
}

/// Name of a component's heartbeat shared-memory section.
pub fn heartbeat_name(component: &str, session_id: u32) -> String {
    format!("Local\\Mindoms.Heartbeat.{session_id}.{component}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Component → supervisor, first message.
    Hello { component: String, pid: u32 },
    /// Component finished starting and runs its main loop (SUP-22).
    Ready { component: String },
    /// Component → supervisor: space this component needs on a monitor (TBW-10). `px = 0`
    /// releases it.
    Reserve {
        component: String,
        monitor: String,
        edge: Edge,
        px: i32,
    },
    /// Component → supervisor: change one setting (COM-10: the supervisor writes the file).
    /// `value` is a TOML value literal.
    Set { key: String, value: String },
    /// Supervisor → components: settings file changed; reload.
    SettingsChanged { generation: u64 },
    /// Supervisor → components: a monitor's full-screen state changed (TBW-20).
    FullScreen { monitor: String, on: bool },
    /// Either direction: begin a normal exit (SUP-31).
    Quit,
    /// Supervisor → components: exit because the shell is restarting (SUP-30): do not hand
    /// tray icons back to Explorer (TRY-21).
    QuitForRestart,
    /// Component → supervisor: restart the whole shell (SUP-30).
    RestartShell,
}

fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '%' => o.push_str("%25"),
            ' ' => o.push_str("%20"),
            '\n' => o.push_str("%0A"),
            '\r' => o.push_str("%0D"),
            c => o.push(c),
        }
    }
    if o.is_empty() {
        o.push_str("%00");
    }
    o
}

fn dec(s: &str) -> Option<String> {
    if s == "%00" {
        return Some(String::new());
    }
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '%' {
            let h: String = it.by_ref().take(2).collect();
            let v = u8::from_str_radix(&h, 16).ok()?;
            o.push(v as char);
        } else {
            o.push(c);
        }
    }
    Some(o)
}

fn edge_str(e: Edge) -> &'static str {
    match e {
        Edge::Left => "left",
        Edge::Top => "top",
        Edge::Right => "right",
        Edge::Bottom => "bottom",
    }
}

fn parse_edge(s: &str) -> Option<Edge> {
    Some(match s {
        "left" => Edge::Left,
        "top" => Edge::Top,
        "right" => Edge::Right,
        "bottom" => Edge::Bottom,
        _ => return None,
    })
}

impl Message {
    /// One line, without the trailing newline.
    pub fn encode(&self) -> String {
        match self {
            Message::Hello { component, pid } => format!("HELLO {} {pid}", enc(component)),
            Message::Ready { component } => format!("READY {}", enc(component)),
            Message::Reserve {
                component,
                monitor,
                edge,
                px,
            } => format!(
                "RESERVE {} {} {} {px}",
                enc(component),
                enc(monitor),
                edge_str(*edge)
            ),
            Message::Set { key, value } => format!("SET {} {}", enc(key), enc(value)),
            Message::SettingsChanged { generation } => format!("SETTINGS-CHANGED {generation}"),
            Message::FullScreen { monitor, on } => {
                format!("FULLSCREEN {} {}", enc(monitor), u8::from(*on))
            }
            Message::Quit => "QUIT".into(),
            Message::QuitForRestart => "QUIT-RESTART".into(),
            Message::RestartShell => "RESTART-SHELL".into(),
        }
    }

    /// Parse one line. Unknown or malformed lines give `None` (and are logged by the caller).
    pub fn decode(line: &str) -> Option<Message> {
        let mut p = line.trim_end_matches(['\r', '\n']).split(' ');
        let verb = p.next()?;
        let mut arg = || p.next().and_then(dec);
        let m = match verb {
            "HELLO" => Message::Hello {
                component: arg()?,
                pid: arg()?.parse().ok()?,
            },
            "READY" => Message::Ready { component: arg()? },
            "RESERVE" => Message::Reserve {
                component: arg()?,
                monitor: arg()?,
                edge: parse_edge(&arg()?)?,
                px: arg()?.parse().ok()?,
            },
            "SET" => Message::Set {
                key: arg()?,
                value: arg()?,
            },
            "SETTINGS-CHANGED" => Message::SettingsChanged {
                generation: arg()?.parse().ok()?,
            },
            "FULLSCREEN" => Message::FullScreen {
                monitor: arg()?,
                on: arg()? == "1",
            },
            "QUIT" => Message::Quit,
            "QUIT-RESTART" => Message::QuitForRestart,
            "RESTART-SHELL" => Message::RestartShell,
            _ => return None,
        };
        Some(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let msgs = vec![
            Message::Hello {
                component: "mindoms-dock".into(),
                pid: 1234,
            },
            Message::Ready {
                component: "mindoms-menubar".into(),
            },
            Message::Reserve {
                component: "mindoms-dock".into(),
                monitor: r"\\.\DISPLAY1".into(),
                edge: Edge::Bottom,
                px: 74,
            },
            Message::Set {
                key: "dock.position".into(),
                value: "\"left side\"".into(),
            },
            Message::Set {
                key: "x".into(),
                value: String::new(),
            },
            Message::SettingsChanged { generation: 7 },
            Message::FullScreen {
                monitor: "M 2%".into(),
                on: true,
            },
            Message::Quit,
            Message::QuitForRestart,
            Message::RestartShell,
        ];
        for m in msgs {
            let line = m.encode();
            assert!(!line.contains('\n'));
            assert_eq!(Message::decode(&line), Some(m), "{line}");
        }
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(Message::decode("NOPE"), None);
        assert_eq!(Message::decode("HELLO x notanumber"), None);
        assert_eq!(Message::decode("RESERVE a b sideways 3"), None);
        assert_eq!(Message::decode(""), None);
    }
}

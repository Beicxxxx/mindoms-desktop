//! Now-playing media for an app's Dock menu (DK-23 section 2), through the system media
//! transport controls. Apps that stop answering must never freeze the Dock: the query runs
//! on a worker thread and the menu waits at most 0.8 s (DK-23c).

use std::sync::mpsc::channel;
use std::time::Duration;

use mindoms_core::apps::identity::AppId;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};

const WAIT: Duration = Duration::from_millis(800);

/// What the menu shows for a playing session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_toggle: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

/// A media command from the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    TogglePlayPause,
    Next,
    Previous,
}

/// Whether a session's source id belongs to an app. Packaged apps report their AUMID; desktop
/// apps report their executable's file name (e.g. `Spotify.exe`).
pub fn session_matches(source: &str, app: &AppId, exe: Option<&str>) -> bool {
    let source = source.trim();
    if source.is_empty() {
        return false;
    }
    match app {
        AppId::Aumid(a) => a.eq_ignore_ascii_case(source),
        AppId::Exe(e) => {
            let path = exe.unwrap_or(e);
            let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
            file.eq_ignore_ascii_case(source) || path.eq_ignore_ascii_case(source)
        }
        AppId::FileManager => false,
    }
}

fn find_session(app: &AppId, exe: Option<&str>) -> Option<Session> {
    let mgr = Manager::RequestAsync().ok()?.join().ok()?;
    let sessions = mgr.GetSessions().ok()?;
    sessions.into_iter().find(|s| {
        s.SourceAppUserModelId()
            .is_ok_and(|id| session_matches(&id.to_string_lossy(), app, exe))
    })
}

fn query(app: &AppId, exe: Option<&str>) -> Option<NowPlaying> {
    let s = find_session(app, exe)?;
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let info = s.GetPlaybackInfo().ok()?;
    let controls = info.Controls().ok()?;
    let title = props
        .Title()
        .map(|t| t.to_string_lossy())
        .unwrap_or_default();
    if title.is_empty() {
        return None;
    }
    Some(NowPlaying {
        title,
        artist: props
            .Artist()
            .map(|t| t.to_string_lossy())
            .unwrap_or_default(),
        playing: info.PlaybackStatus().ok() == Some(PlaybackStatus::Playing),
        can_toggle: controls.IsPlayPauseToggleEnabled().unwrap_or(true),
        can_next: controls.IsNextEnabled().unwrap_or(false),
        can_previous: controls.IsPreviousEnabled().unwrap_or(false),
    })
}

/// Now playing for an app, or `None` after 0.8 s.
pub fn now_playing(app: &AppId, exe: Option<&str>) -> Option<NowPlaying> {
    let (tx, rx) = channel();
    let app = app.clone();
    let exe = exe.map(str::to_owned);
    std::thread::Builder::new()
        .name("media-query".into())
        .spawn(move || {
            let _ = tx.send(query(&app, exe.as_deref()));
        })
        .ok()?;
    match rx.recv_timeout(WAIT) {
        Ok(v) => v,
        Err(_) => {
            tracing::info!("media session did not answer within 0.8 s");
            None
        }
    }
}

/// Send a media command; never waits on the UI thread.
pub fn send(app: AppId, exe: Option<String>, cmd: Command) {
    std::thread::spawn(move || {
        let Some(s) = find_session(&app, exe.as_deref()) else {
            return;
        };
        let op = match cmd {
            Command::TogglePlayPause => s.TryTogglePlayPauseAsync(),
            Command::Next => s.TrySkipNextAsync(),
            Command::Previous => s.TrySkipPreviousAsync(),
        };
        if let Ok(op) = op {
            let _ = op.join();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching() {
        let exe = AppId::Exe("c:\\users\\a\\appdata\\roaming\\spotify\\spotify.exe".into());
        assert!(session_matches("Spotify.exe", &exe, None));
        assert!(!session_matches("chrome.exe", &exe, None));
        let store = AppId::Aumid("spotifyab.spotifymusic_zpdnekdrzrea0!spotify".into());
        assert!(session_matches(
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
            &store,
            None
        ));
        assert!(!session_matches("", &store, None));
    }
}

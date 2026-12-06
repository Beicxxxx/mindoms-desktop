//! Reading, writing and watching `settings.toml` (COM-10).
//!
//! Only the supervisor writes the file (the spec warns that packaged settings UIs may be
//! redirected to another copy). Components ask it to change a value over IPC. Writes happen on
//! a background thread, coalesced, and atomically, so the UI never waits for the disk and a
//! kill mid-write cannot damage the file.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, SystemTime};

use mindoms_core::atomic_file;
use mindoms_core::settings::Settings;
use toml_edit_free::set_dotted;

/// Load settings leniently; every problem is logged and replaced by the default (COM-10b).
pub fn load(path: &Path) -> Settings {
    atomic_file::clean_stale_temps(path);
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let (s, warnings) = Settings::from_toml_str(&text);
            for w in warnings {
                tracing::warn!("{w}");
            }
            s
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => {
            tracing::warn!(
                "settings: cannot read {}: {e}; using defaults",
                path.display()
            );
            Settings::default()
        }
    }
}

/// Apply `key = value` (dotted key, TOML value literal) to `settings`. The result is clamped.
pub fn apply_set(settings: &Settings, key: &str, value: &str) -> Result<Settings, String> {
    let text = settings.to_toml_string();
    let new_text = set_dotted(&text, key, value)?;
    let (s, warnings) = Settings::from_toml_str(&new_text);
    if let Some(w) = warnings.first() {
        return Err(w.to_string());
    }
    Ok(s)
}

/// Background, coalescing, atomic writer.
pub struct SettingsWriter {
    tx: Sender<Settings>,
}

impl SettingsWriter {
    pub fn spawn(path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<Settings>();
        std::thread::Builder::new()
            .name("settings-writer".into())
            .spawn(move || writer_loop(&path, rx))
            .expect("spawn settings writer");
        Self { tx }
    }

    /// Queue a write. Returns immediately (M1 "设置异步写盘").
    pub fn save(&self, s: Settings) {
        let _ = self.tx.send(s);
    }
}

fn writer_loop(path: &Path, rx: Receiver<Settings>) {
    while let Ok(mut s) = rx.recv() {
        // Coalesce bursts: keep only the newest value.
        while let Ok(newer) = rx.try_recv() {
            s = newer;
        }
        if let Err(e) = atomic_file::write(path, s.to_toml_string().as_bytes()) {
            tracing::error!("settings: cannot write {}: {e}", path.display());
        }
    }
}

/// Polls the settings file and reports changes within about half a second (COM-10: all
/// processes apply a change within 1 s).
pub fn watch(path: PathBuf, on_change: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("settings-watch".into())
        .spawn(move || {
            let stamp = |p: &Path| -> Option<(SystemTime, u64)> {
                let m = std::fs::metadata(p).ok()?;
                Some((m.modified().ok()?, m.len()))
            };
            let mut last = stamp(&path);
            loop {
                std::thread::sleep(Duration::from_millis(400));
                let now = stamp(&path);
                if now != last {
                    last = now;
                    on_change();
                }
            }
        })
        .expect("spawn settings watcher");
}

/// Minimal dotted-key setter on TOML text, without an extra dependency.
mod toml_edit_free {
    pub fn set_dotted(text: &str, key: &str, value: &str) -> Result<String, String> {
        let mut root: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
        let parsed: toml::Value = format!("v = {value}")
            .parse::<toml::Table>()
            .map_err(|e| format!("invalid value {value}: {e}"))?
            .remove("v")
            .ok_or("missing value")?;
        let mut parts: Vec<&str> = key.split('.').collect();
        let last = parts.pop().ok_or("empty key")?;
        let mut t = &mut root;
        for p in parts {
            t = t
                .entry(p)
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
                .ok_or_else(|| format!("{p} is not a table"))?;
        }
        t.insert(last.to_owned(), parsed);
        toml::to_string(&root).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mindoms_core::settings::DockPosition;

    #[test]
    fn set_one_value() {
        let s = Settings::default();
        let s2 = apply_set(&s, "dock.position", "\"left\"").unwrap();
        assert_eq!(s2.dock.position, DockPosition::Left);
        assert!(apply_set(&s, "dock.position", "\"top\"").is_err());
        let s3 = apply_set(&s, "dock.icon_size", "500").unwrap_err();
        assert!(s3.contains("out of range"));
    }

    #[test]
    fn writer_writes_latest() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("settings.toml");
        let w = SettingsWriter::spawn(p.clone());
        let mut s = Settings::default();
        for i in 0..5 {
            s.dock.icon_size = 40.0 + i as f32;
            w.save(s.clone());
        }
        for _ in 0..250 {
            std::thread::sleep(Duration::from_millis(20));
            if load(&p).dock.icon_size == 44.0 {
                return;
            }
        }
        panic!("latest settings not written");
    }
}

//! Launch arguments for Chromium-based browsers and Electron apps (APP-24, DK-22).
//!
//! Chromium stops painting windows it believes are covered. Mindoms's thumbnails and open
//! animations would then show black or frozen content, so apps started from the Dock get the
//! switch that turns that detection off.

use std::path::Path;

/// Chromium switch that disables native window occlusion tracking.
pub const NO_OCCLUSION_ARG: &str = "--disable-features=CalculateNativeWinOcclusion";

/// Chromium switch for "open a new window".
pub const NEW_WINDOW_ARG: &str = "--new-window";

/// Executable names of well-known Chromium browsers (lower case).
pub const KNOWN_BROWSERS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "brave.exe",
    "vivaldi.exe",
    "opera.exe",
    "chromium.exe",
    "thorium.exe",
    "arc.exe",
    "yandex.exe",
    "360chrome.exe",
    "qqbrowser.exe",
];

/// Files that sit next to every Chromium/Electron runtime.
const RUNTIME_MARKERS: &[&str] = &["resources.pak", "icudtl.dat"];
const SNAPSHOT_MARKERS: &[&str] = &["v8_context_snapshot.bin", "snapshot_blob.bin"];

/// Whether the executable is a known Chromium browser.
pub fn is_known_browser(exe: &Path) -> bool {
    let name = file_name_lower(exe);
    KNOWN_BROWSERS.contains(&name.as_str())
}

/// Lower-cased file name, splitting on both `\\` and `/` so Windows paths work on any host.
pub fn file_name_lower(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase()
}

/// Whether `dir` holds a Chromium runtime (resource pack, ICU data and a V8 snapshot).
pub fn dir_has_chromium_runtime(dir: &Path) -> bool {
    RUNTIME_MARKERS.iter().all(|m| dir.join(m).is_file())
        && SNAPSHOT_MARKERS.iter().any(|m| dir.join(m).is_file())
}

/// How an executable relates to Chromium.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChromiumKind {
    NotChromium,
    /// The executable is the Chromium/Electron process itself.
    Direct,
    /// A Squirrel-style launcher (`Update.exe`) whose real app lives in an `app-x.y.z`
    /// sub-folder; arguments must be forwarded with `--process-start-args`.
    SquirrelLauncher {
        real_exe_name: String,
    },
}

/// Detect the kind of `exe`. `launcher_args` are the arguments the shortcut already passes
/// (Squirrel shortcuts look like `Update.exe --processStart Foo.exe`).
pub fn detect(exe: &Path, launcher_args: &str) -> ChromiumKind {
    if is_known_browser(exe) {
        return ChromiumKind::Direct;
    }
    let Some(dir) = exe.parent() else {
        return ChromiumKind::NotChromium;
    };
    if dir_has_chromium_runtime(dir) {
        return ChromiumKind::Direct;
    }
    let is_update = exe
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("update.exe"));
    if is_update {
        if let Some(real) = squirrel_process_start(launcher_args) {
            let has_runtime = std::fs::read_dir(dir).ok().is_some_and(|it| {
                it.flatten().any(|e| {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    n.starts_with("app-") && dir_has_chromium_runtime(&e.path())
                })
            });
            if has_runtime {
                return ChromiumKind::SquirrelLauncher {
                    real_exe_name: real,
                };
            }
        }
    }
    ChromiumKind::NotChromium
}

fn squirrel_process_start(args: &str) -> Option<String> {
    let mut it = args.split_whitespace();
    while let Some(a) = it.next() {
        if a.eq_ignore_ascii_case("--processStart") {
            return it.next().map(|s| s.trim_matches('"').to_owned());
        }
    }
    None
}

/// Extra arguments to append when starting `kind`.
pub fn extra_args(kind: &ChromiumKind, no_occlusion: bool, new_window: bool) -> Vec<String> {
    let mut chromium_args: Vec<&str> = Vec::new();
    if no_occlusion {
        chromium_args.push(NO_OCCLUSION_ARG);
    }
    if new_window {
        chromium_args.push(NEW_WINDOW_ARG);
    }
    if chromium_args.is_empty() {
        return Vec::new();
    }
    match kind {
        ChromiumKind::NotChromium => Vec::new(),
        ChromiumKind::Direct => chromium_args.into_iter().map(String::from).collect(),
        ChromiumKind::SquirrelLauncher { .. } => vec![
            "--process-start-args".to_owned(),
            format!("\"{}\"", chromium_args.join(" ")),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn known_browsers() {
        assert!(is_known_browser(Path::new(
            r"C:\Google\Chrome\Application\chrome.exe"
        )));
        assert!(is_known_browser(Path::new("/x/MSEDGE.EXE")));
        assert!(!is_known_browser(Path::new("/x/notepad.exe")));
    }

    #[test]
    fn detects_electron_by_runtime_files() {
        let d = tempfile::tempdir().unwrap();
        for f in [
            "resources.pak",
            "icudtl.dat",
            "v8_context_snapshot.bin",
            "Foo.exe",
        ] {
            fs::write(d.path().join(f), b"").unwrap();
        }
        assert_eq!(detect(&d.path().join("Foo.exe"), ""), ChromiumKind::Direct);
        // PROTECT-CHECKED: test temp directory.
        fs::remove_file(d.path().join("icudtl.dat")).unwrap();
        assert_eq!(
            detect(&d.path().join("Foo.exe"), ""),
            ChromiumKind::NotChromium
        );
    }

    #[test]
    fn squirrel_forwards_args() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("app-1.2.3");
        fs::create_dir_all(&app).unwrap();
        for f in ["resources.pak", "icudtl.dat", "snapshot_blob.bin"] {
            fs::write(app.join(f), b"").unwrap();
        }
        fs::write(d.path().join("Update.exe"), b"").unwrap();
        let k = detect(
            &d.path().join("Update.exe"),
            "--processStart \"Discord.exe\"",
        );
        assert_eq!(
            k,
            ChromiumKind::SquirrelLauncher {
                real_exe_name: "Discord.exe".into()
            }
        );
        assert_eq!(
            extra_args(&k, true, false),
            [
                "--process-start-args".to_owned(),
                format!("\"{NO_OCCLUSION_ARG}\"")
            ]
        );
    }

    #[test]
    fn setting_off_adds_nothing() {
        assert!(extra_args(&ChromiumKind::Direct, false, false).is_empty());
        assert_eq!(
            extra_args(&ChromiumKind::Direct, true, false),
            [NO_OCCLUSION_ARG]
        );
    }
}

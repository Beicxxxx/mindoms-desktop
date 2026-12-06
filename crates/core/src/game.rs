//! Game detection shared by injection rules and game mode (P0X-10, P0X-04, P0X-06).
//!
//! Only the executable path, files around it, window class names, the window rectangle and the
//! system's full-screen state are used. The target process is never opened beyond
//! "limited query" and its memory and modules are never read: some anti-cheat software treats
//! that as an attack. File checks touch only the file system and must run off the UI thread.

use std::path::{Path, PathBuf};

/// Why a process counts as a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameReason {
    UserList,
    LibraryFolder(&'static str),
    Engine(&'static str),
    AntiCheat(&'static str),
    WindowClass(&'static str),
    FullScreen,
}

/// The result of a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Game(GameReason),
    Launcher,
    WallpaperApp,
    NotGame,
}

impl Verdict {
    pub fn is_game(&self) -> bool {
        matches!(self, Verdict::Game(_))
    }
}

/// User lists (P0X-04). Entries are executable file names or full paths, case-insensitive.
#[derive(Debug, Clone, Default)]
pub struct UserLists {
    pub treat_as_game: Vec<String>,
    pub treat_as_app: Vec<String>,
    pub never_load: Vec<String>,
}

fn list_contains(list: &[String], exe_key: &str, exe_name: &str) -> bool {
    list.iter().any(|e| {
        let e = norm(e);
        e == exe_key || e == exe_name
    })
}

/// Facts about the process and its foreground window.
#[derive(Debug, Clone, Default)]
pub struct ProcessFacts {
    pub exe: PathBuf,
    pub window_class: Option<String>,
    /// System reports a running full-screen Direct3D app (`QUNS_RUNNING_D3D_FULL_SCREEN`), or
    /// the borderless foreground window covers its monitor.
    pub full_screen: bool,
}

const LIBRARY_FOLDERS: &[(&str, &str)] = &[
    (r"\steamapps\common\", "Steam library"),
    (r"\epic games\", "Epic Games"),
    (r"\xboxgames\", "Xbox"),
    (r"\gog games\", "GOG"),
    (r"\gog galaxy\games\", "GOG"),
    (r"\ubisoft game launcher\games\", "Ubisoft"),
    (r"\ubisoft\ubisoft game launcher\games\", "Ubisoft"),
    (r"\ea games\", "EA"),
    (r"\origin games\", "EA"),
    (r"\riot games\", "Riot Games"),
    (r"\battle.net\games\", "Battle.net"),
];

/// Game launchers: never games themselves (exe names).
const LAUNCHER_EXES: &[&str] = &[
    "steam.exe",
    "steamwebhelper.exe",
    "steamservice.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "eadesktop.exe",
    "eabackgroundservice.exe",
    "origin.exe",
    "upc.exe",
    "ubisoftconnect.exe",
    "uplaywebcore.exe",
    "battle.net.exe",
    "agent.exe",
    "galaxyclient.exe",
    "galaxyclient helper.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "riotclientuxrender.exe",
    "rockstarservice.exe",
    "playnite.desktopapp.exe",
    "xboxpcapp.exe",
    "gamebar.exe",
];

/// Launchers recognised by folder (their exe has a generic name such as `launcher.exe`).
const LAUNCHER_FOLDERS: &[&str] = &[
    r"\rockstar games\launcher\",
    r"\hoyoplay\",
    r"\riot client\",
    r"\steam\bin\",
];

const WALLPAPER_EXES: &[&str] = &[
    "wallpaper32.exe",
    "wallpaper64.exe",
    "livelywpf.exe",
    "lively.exe",
];
const WALLPAPER_FOLDERS: &[&str] = &[r"\wallpaper_engine\", r"\lively wallpaper\"];

/// Anti-cheat files or folders (lower case) looked for in the exe folder and two levels up.
const ANTI_CHEAT: &[(&str, &str)] = &[
    ("easyanticheat", "Easy Anti-Cheat"),
    ("easyanticheat_eos", "Easy Anti-Cheat"),
    ("easyanticheat_x64.dll", "Easy Anti-Cheat"),
    ("start_protected_game.exe", "Easy Anti-Cheat"),
    ("battleye", "BattlEye"),
    ("beclient_x64.dll", "BattlEye"),
    ("beservice_x64.exe", "BattlEye"),
    ("vgc.exe", "Riot Vanguard"),
    ("riot vanguard", "Riot Vanguard"),
    ("gameguard", "nProtect GameGuard"),
    ("gameguard.des", "nProtect GameGuard"),
    ("xigncode", "XIGNCODE"),
    ("x3.xem", "XIGNCODE"),
    ("pnkbstra.exe", "PunkBuster"),
    ("pnkbstrb.exe", "PunkBuster"),
    ("equ8", "EQU8"),
    ("ace-base64.sys", "ACE"),
    ("anticheatexpert", "ACE"),
    ("mhyprot2.sys", "mhyprot"),
];

const ENGINE_CLASSES: &[(&str, &str)] = &[
    ("UnityWndClass", "Unity"),
    ("UnrealWindow", "Unreal"),
    ("SDL_app", "SDL"),
    ("GLFW30", "GLFW"),
    ("LWJGL", "LWJGL"),
    ("Engine", "Godot"),
    ("CryENGINE", "CryEngine"),
    ("Valve001", "Source"),
    ("SDL_Window", "SDL"),
];

fn norm(s: &str) -> String {
    s.replace('/', "\\").to_lowercase()
}

fn file_name_lower(key: &str) -> String {
    key.rsplit('\\').next().unwrap_or("").to_owned()
}

/// Up to three folders: the exe's folder and its two parents.
fn nearby_dirs(exe: &Path) -> Vec<PathBuf> {
    exe.ancestors()
        .skip(1)
        .take(3)
        .map(Path::to_path_buf)
        .collect()
}

fn dir_has(dir: &Path, name_lower: &str) -> bool {
    std::fs::read_dir(dir).ok().is_some_and(|it| {
        it.flatten()
            .any(|e| e.file_name().to_string_lossy().to_lowercase() == name_lower)
    })
}

/// Look for anti-cheat markers near the executable (file-system work; run off the UI thread).
pub fn anti_cheat_marker(exe: &Path) -> Option<&'static str> {
    for dir in nearby_dirs(exe) {
        let Ok(it) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in it.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if let Some((_, label)) = ANTI_CHEAT.iter().find(|(m, _)| *m == n) {
                return Some(label);
            }
        }
    }
    None
}

/// Look for game-engine markers near the executable.
pub fn engine_marker(exe: &Path) -> Option<&'static str> {
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let dir = exe.parent()?;
    if dir_has(dir, "unityplayer.dll") || dir_has(dir, &format!("{stem}_data")) {
        return Some("Unity");
    }
    if dir_has(dir, &format!("{stem}.pck")) {
        return Some("Godot");
    }
    // Unreal: <root>\<Game>\Binaries\Win64\<exe> with <root>\Engine.
    let key = norm(&exe.to_string_lossy());
    if key.contains(r"\binaries\win64\") || key.contains(r"\binaries\wingdk\") {
        for d in exe.ancestors().skip(1).take(5) {
            if dir_has(d, "engine") {
                return Some("Unreal");
            }
        }
    }
    None
}

/// Classify a process (P0X-10). `facts.exe` is the full executable path.
pub fn classify(facts: &ProcessFacts, user: &UserLists) -> Verdict {
    let key = norm(&facts.exe.to_string_lossy());
    let name = file_name_lower(&key);

    if WALLPAPER_EXES.contains(&name.as_str()) || WALLPAPER_FOLDERS.iter().any(|f| key.contains(f))
    {
        return Verdict::WallpaperApp;
    }
    if LAUNCHER_EXES.contains(&name.as_str()) || LAUNCHER_FOLDERS.iter().any(|f| key.contains(f)) {
        return Verdict::Launcher;
    }
    if list_contains(&user.treat_as_game, &key, &name) {
        return Verdict::Game(GameReason::UserList);
    }
    // Anti-cheat cannot be overridden by "treat as app".
    if let Some(ac) = anti_cheat_marker(&facts.exe) {
        return Verdict::Game(GameReason::AntiCheat(ac));
    }
    if list_contains(&user.treat_as_app, &key, &name) {
        return Verdict::NotGame;
    }
    if let Some((_, label)) = LIBRARY_FOLDERS.iter().find(|(f, _)| key.contains(f)) {
        return Verdict::Game(GameReason::LibraryFolder(label));
    }
    if let Some(e) = engine_marker(&facts.exe) {
        return Verdict::Game(GameReason::Engine(e));
    }
    if let Some(class) = &facts.window_class {
        if let Some((_, label)) = ENGINE_CLASSES.iter().find(|(c, _)| c == class) {
            return Verdict::Game(GameReason::WindowClass(label));
        }
    }
    if facts.full_screen {
        return Verdict::Game(GameReason::FullScreen);
    }
    Verdict::NotGame
}

/// Whether a Mindoms component may ever be loaded into this process (P0X-04). Launchers and
/// "never load" entries are refused too; anti-cheat is refused even if the user allowed it.
pub fn may_inject(facts: &ProcessFacts, user: &UserLists) -> bool {
    let key = norm(&facts.exe.to_string_lossy());
    let name = file_name_lower(&key);
    if list_contains(&user.never_load, &key, &name) {
        return false;
    }
    match classify(facts, user) {
        Verdict::NotGame | Verdict::WallpaperApp => true,
        // Full screen alone is only for game mode, never a permanent injection decision.
        Verdict::Game(GameReason::FullScreen) => true,
        Verdict::Game(_) | Verdict::Launcher => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn facts(p: &Path) -> ProcessFacts {
        ProcessFacts {
            exe: p.to_path_buf(),
            ..Default::default()
        }
    }

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }

    // P0X-10a.
    #[test]
    fn detects_each_marker_kind() {
        let d = tempfile::tempdir().unwrap();
        let u = UserLists::default();

        let steam = d
            .path()
            .join("SteamLibrary/steamapps/common/Hades/Hades.exe");
        touch(&steam);
        assert_eq!(
            classify(&facts(&steam), &u),
            Verdict::Game(GameReason::LibraryFolder("Steam library"))
        );

        let unity = d.path().join("Games/Cozy/Cozy.exe");
        touch(&unity);
        fs::create_dir_all(d.path().join("Games/Cozy/Cozy_Data")).unwrap();
        assert_eq!(
            classify(&facts(&unity), &u),
            Verdict::Game(GameReason::Engine("Unity"))
        );

        let unreal = d
            .path()
            .join("Games/Shooter/Shooter/Binaries/Win64/Shooter-Win64-Shipping.exe");
        touch(&unreal);
        fs::create_dir_all(d.path().join("Games/Shooter/Engine")).unwrap();
        assert_eq!(
            classify(&facts(&unreal), &u),
            Verdict::Game(GameReason::Engine("Unreal"))
        );

        let eac = d.path().join("Games/Arena/bin/Arena.exe");
        touch(&eac);
        fs::create_dir_all(d.path().join("Games/Arena/EasyAntiCheat")).unwrap();
        assert_eq!(
            classify(&facts(&eac), &u),
            Verdict::Game(GameReason::AntiCheat("Easy Anti-Cheat"))
        );
    }

    // P0X-10b.
    #[test]
    fn launchers_and_wallpaper_apps_are_not_games() {
        let d = tempfile::tempdir().unwrap();
        let u = UserLists::default();
        for (p, v) in [
            ("Steam/steam.exe", Verdict::Launcher),
            (
                "Epic Games/Launcher/Portal/Binaries/Win64/EpicGamesLauncher.exe",
                Verdict::Launcher,
            ),
            ("Rockstar Games/Launcher/Launcher.exe", Verdict::Launcher),
            ("HoYoPlay/launcher.exe", Verdict::Launcher),
            (
                "Steam/steamapps/common/wallpaper_engine/wallpaper64.exe",
                Verdict::WallpaperApp,
            ),
        ] {
            let path = d.path().join(p);
            touch(&path);
            assert_eq!(classify(&facts(&path), &u), v, "{p}");
        }
    }

    // P0X-04c.
    #[test]
    fn anti_cheat_beats_treat_as_app() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("Free/Game.exe");
        touch(&exe);
        fs::create_dir_all(d.path().join("Free/EasyAntiCheat")).unwrap();
        let u = UserLists {
            treat_as_app: vec!["game.exe".into()],
            ..Default::default()
        };
        assert!(!may_inject(&facts(&exe), &u));
    }

    #[test]
    fn treat_as_app_overrides_library_and_full_screen_is_not_permanent() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("steamapps/common/Tool/tool.exe");
        touch(&exe);
        let u = UserLists {
            treat_as_app: vec!["TOOL.EXE".into()],
            ..Default::default()
        };
        assert_eq!(classify(&facts(&exe), &u), Verdict::NotGame);

        let player = d.path().join("VLC/vlc.exe");
        touch(&player);
        let f = ProcessFacts {
            exe: player,
            full_screen: true,
            ..Default::default()
        };
        assert!(classify(&f, &UserLists::default()).is_game());
        assert!(may_inject(&f, &UserLists::default()));
    }

    #[test]
    fn never_load_list_blocks_injection() {
        let f = ProcessFacts {
            exe: PathBuf::from("/x/notepad.exe"),
            ..Default::default()
        };
        let u = UserLists {
            never_load: vec!["notepad.exe".into()],
            ..Default::default()
        };
        assert!(!may_inject(&f, &u));
        assert!(may_inject(&f, &UserLists::default()));
    }

    #[test]
    fn window_class_detection() {
        let f = ProcessFacts {
            exe: PathBuf::from("/nowhere/x.exe"),
            window_class: Some("UnityWndClass".into()),
            full_screen: false,
        };
        assert_eq!(
            classify(&f, &UserLists::default()),
            Verdict::Game(GameReason::WindowClass("Unity"))
        );
    }
}

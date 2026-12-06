//! Starting apps and files from the Dock (APP-21 to APP-24, APP-33, DK-22), and reading
//! shortcuts (APP-04, DK-42).
//!
//! Everything that can block (shell execution, app activation) runs on a short-lived thread
//! with its own COM apartment, so the Dock's UI thread never waits on another app (APP-22).

use std::path::{Path, PathBuf};

use mindoms_common::apps;
use mindoms_common::win::{from_wide, WideString};
use mindoms_core::apps::chromium::{self, ChromiumKind};
use mindoms_core::apps::identity::{is_store_app_path, AppId};
use mindoms_core::apps::package::{resolve_store_launch, StoreLaunchError};
use mindoms_core::apps::pinned::PinnedApp;
use mindoms_core::apps::versioned_path;
use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER,
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, STGM_READ,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, FOLDERID_Downloads, FOLDERID_Startup,
    IApplicationActivationManager, IShellLinkW, SHCreateShellItemArrayFromIDLists,
    SHGetKnownFolderPath, SHParseDisplayName, ShellExecuteExW, ShellLink, AO_NONE, KF_FLAG_DEFAULT,
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Run `f` on a new thread with an STA (shell calls need one).
fn on_thread(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            // SAFETY: first COM call on this new thread.
            let _ =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            f();
        });
}

fn quote(s: &str) -> String {
    if s.contains(' ') && !s.starts_with('"') {
        format!("\"{s}\"")
    } else {
        s.to_owned()
    }
}

/// `ShellExecuteEx` with the `open` verb; blocks until the target has been handed off.
fn shell_execute(file: &str, args: &str, dir: Option<&str>) -> bool {
    let f = WideString::new(file);
    let a = WideString::new(args);
    let d = dir.map(WideString::new);
    let verb = WideString::new("open");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb.as_pcwstr(),
        lpFile: f.as_pcwstr(),
        lpParameters: if args.is_empty() {
            PCWSTR::null()
        } else {
            a.as_pcwstr()
        },
        lpDirectory: d.as_ref().map_or(PCWSTR::null(), |d| d.as_pcwstr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call; the process handle is closed below.
    unsafe {
        let ok = ShellExecuteExW(&mut info).is_ok();
        if !info.hProcess.is_invalid() {
            let _ = windows::Win32::Foundation::CloseHandle(info.hProcess);
        }
        if !ok {
            tracing::warn!("cannot start {file}");
        }
        ok
    }
}

/// Activate a packaged app by AUMID (APP-22). Blocks; call on a worker thread.
fn activate_aumid(aumid: &str, args: &str) -> bool {
    // SAFETY: plain COM activation.
    unsafe {
        let m: windows::core::Result<IApplicationActivationManager> =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER);
        match m.and_then(|m| {
            m.ActivateApplication(&HSTRING::from(aumid), &HSTRING::from(args), AO_NONE)
        }) {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("cannot activate {aumid}: {e}");
                false
            }
        }
    }
}

const APPS_FOLDER: &str = "shell:AppsFolder\\";

/// What a shortcut points to.
#[derive(Debug, Clone, Default)]
pub struct Shortcut {
    pub target: Option<String>,
    pub args: String,
    pub dir: Option<String>,
    pub aumid: Option<String>,
}

/// Read a `.lnk` file. The calling thread must have COM initialized.
pub fn read_shortcut(lnk: &str) -> Option<Shortcut> {
    // SAFETY: plain COM calls on objects created here.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        pf.Load(&HSTRING::from(lnk), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        let mut sc = Shortcut::default();
        if link.GetPath(&mut buf, std::ptr::null_mut(), 0).is_ok() {
            let t = from_wide(&buf);
            if !t.is_empty() {
                sc.target = Some(t);
            }
        }
        buf.fill(0);
        if link.GetArguments(&mut buf).is_ok() {
            sc.args = from_wide(&buf);
        }
        buf.fill(0);
        if link.GetWorkingDirectory(&mut buf).is_ok() {
            let d = from_wide(&buf);
            if !d.is_empty() {
                sc.dir = Some(d);
            }
        }
        if let Ok(store) = link.cast::<IPropertyStore>() {
            if let Ok(v) = store.GetValue(&PKEY_AppUserModel_ID) {
                let s = v.to_string();
                if !s.trim().is_empty() {
                    sc.aumid = Some(s);
                }
            }
        }
        Some(sc)
    }
}

fn file_manager_exe() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    format!("{root}\\explorer.exe")
}

fn read_manifest(folder: &Path) -> Option<String> {
    std::fs::read_to_string(folder.join("AppxManifest.xml")).ok()
}

/// Outcome of a launch that the caller must apply on the UI thread.
#[derive(Debug, Clone)]
pub enum PinUpdate {
    /// The pin's executable moved (APP-21, APP-23): store the new path.
    Exe(AppId, String),
    /// The packaged app is gone (APP-23 boundary).
    Missing(AppId),
}

/// Start a pinned app (APP-30 step 1). `done` runs on the worker thread with any update the
/// pinned list needs.
pub fn launch_pinned(
    app: PinnedApp,
    no_occlusion: bool,
    done: impl FnOnce(Option<PinUpdate>) + Send + 'static,
) {
    on_thread("launch", move || {
        done(launch_pinned_now(&app, no_occlusion))
    });
}

fn launch_pinned_now(app: &PinnedApp, no_occlusion: bool) -> Option<PinUpdate> {
    if app.id == AppId::FileManager {
        shell_execute(&file_manager_exe(), "", None);
        return None;
    }
    if let Some(aumid) = app.target.strip_prefix(APPS_FOLDER) {
        activate_aumid(aumid, "");
        return None;
    }
    // APP-22/23: packaged app pinned by its executable.
    if let Some(exe) = app.exe.as_deref().filter(|e| is_store_app_path(e)) {
        return match resolve_store_launch(Path::new(exe), read_manifest) {
            Ok(l) => {
                activate_aumid(&l.aumid, "");
                l.updated_exe
                    .map(|p| PinUpdate::Exe(app.id.clone(), p.to_string_lossy().into_owned()))
            }
            Err(StoreLaunchError::NotInstalled) => Some(PinUpdate::Missing(app.id.clone())),
            Err(e) => {
                tracing::warn!("cannot start packaged app {exe}: {e:?}");
                None
            }
        };
    }
    let target = app.target.clone();
    let lower = target.to_lowercase();
    if lower.ends_with(".exe") {
        // APP-21: versioned folders.
        let (path, update) = match versioned_path::resolve_latest(Path::new(&target)) {
            Some(p) if p != Path::new(&target) => {
                let s = p.to_string_lossy().into_owned();
                (s.clone(), Some(PinUpdate::Exe(app.id.clone(), s)))
            }
            _ => (target.clone(), None),
        };
        let kind = chromium::detect(Path::new(&path), "");
        let args = chromium::extra_args(&kind, no_occlusion, false).join(" ");
        shell_execute(&path, &args, None);
        return update;
    }
    if lower.ends_with(".lnk") {
        if let Some(sc) = read_shortcut(&target) {
            if let Some(t) = sc.target.as_deref() {
                let kind = chromium::detect(Path::new(t), &sc.args);
                let extra = chromium::extra_args(&kind, no_occlusion, false);
                if kind != ChromiumKind::NotChromium && !extra.is_empty() {
                    let args = format!("{} {}", sc.args, extra.join(" "));
                    shell_execute(t, args.trim(), sc.dir.as_deref());
                    return None;
                }
            }
        }
    }
    shell_execute(&target, "", None);
    None
}

/// Open a new instance or window of a running app (DK-22).
pub fn new_instance(id: AppId, exe: Option<String>, no_occlusion: bool) {
    on_thread("launch", move || match &id {
        AppId::FileManager => {
            shell_execute(&file_manager_exe(), "", None);
        }
        AppId::Aumid(a) if exe.as_deref().is_none_or(is_store_app_path) => {
            activate_aumid(a, "");
        }
        _ => {
            let Some(exe) = exe.or(match &id {
                AppId::Exe(e) => Some(e.clone()),
                _ => None,
            }) else {
                return;
            };
            let kind = chromium::detect(Path::new(&exe), "");
            let args = chromium::extra_args(&kind, no_occlusion, true).join(" ");
            shell_execute(&exe, &args, None);
        }
    });
}

/// Open a file, folder or `shell:` location with its default handler.
pub fn open(target: String) {
    on_thread("open", move || {
        shell_execute(&target, "", None);
    });
}

/// Select `path` in a new file manager window.
pub fn show_in_folder(path: String) {
    on_thread("open", move || {
        shell_execute(
            &file_manager_exe(),
            &format!("/select,{}", quote(&path)),
            None,
        );
    });
}

/// Open `files` with an app (DK-41).
pub fn open_with(app: PinnedOrRunning, files: Vec<String>) {
    on_thread("open-with", move || {
        let quoted: Vec<String> = files.iter().map(|f| format!("\"{f}\"")).collect();
        match app {
            PinnedOrRunning::Aumid(a) => {
                if !activate_for_files(&a, &files) {
                    activate_aumid(&a, &quoted.join(" "));
                }
            }
            PinnedOrRunning::Exe(e) => {
                shell_execute(&e, &quoted.join(" "), None);
            }
        }
    });
}

/// How to hand files to an app.
#[derive(Debug, Clone)]
pub enum PinnedOrRunning {
    Aumid(String),
    Exe(String),
}

fn activate_for_files(aumid: &str, files: &[String]) -> bool {
    // SAFETY: PIDLs are freed below; COM objects are released on drop.
    unsafe {
        let mut pidls: Vec<*const ITEMIDLIST> = Vec::new();
        for f in files {
            let mut p: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(f.as_str()), None, &mut p, 0, None).is_ok() {
                pidls.push(p);
            }
        }
        let ok = (|| -> windows::core::Result<()> {
            let arr = SHCreateShellItemArrayFromIDLists(&pidls)?;
            let m: IApplicationActivationManager =
                CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
            m.ActivateForFile(&HSTRING::from(aumid), &arr, &HSTRING::from("open"))?;
            Ok(())
        })()
        .is_ok();
        for p in pidls {
            CoTaskMemFree(Some(p as *const _));
        }
        ok
    }
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: the returned string is freed after copying.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

pub fn downloads_folder() -> Option<PathBuf> {
    known_folder(&FOLDERID_Downloads)
}

fn startup_link(name: &str) -> Option<PathBuf> {
    Some(known_folder(&FOLDERID_Startup)?.join(format!(
        "{}.lnk",
        mindoms_core::apps::startup_shortcut_name(name)
    )))
}

/// Whether "Open at Login" is on for an app (APP-33: the shortcut decides).
pub fn opens_at_login(name: &str) -> bool {
    startup_link(name).is_some_and(|p| p.exists())
}

/// Turn "Open at Login" on or off (APP-33).
pub fn set_open_at_login(app: &PinnedApp, on: bool) {
    let Some(link) = startup_link(&app.name) else {
        return;
    };
    if !on {
        // PROTECT-CHECKED: only the startup shortcut Mindoms named for this app is removed.
        if let Err(e) = std::fs::remove_file(&link) {
            tracing::warn!("cannot remove startup shortcut: {e}");
        }
        return;
    }
    if app.target.to_lowercase().ends_with(".lnk") {
        if let Err(e) = std::fs::copy(&app.target, &link) {
            tracing::warn!("cannot create startup shortcut: {e}");
        }
        return;
    }
    // SAFETY: plain COM calls; the PIDL is freed below.
    let r = unsafe {
        (|| -> windows::core::Result<()> {
            let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            if app.target.starts_with("shell:") {
                let mut p: *mut ITEMIDLIST = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(app.target.as_str()), None, &mut p, 0, None)?;
                let r = sl.SetIDList(p);
                CoTaskMemFree(Some(p as *const _));
                r?;
            } else {
                sl.SetPath(&HSTRING::from(app.target.as_str()))?;
            }
            let pf: IPersistFile = sl.cast()?;
            pf.Save(&HSTRING::from(link.to_string_lossy().as_ref()), true)
        })()
    };
    if let Err(e) = r {
        tracing::warn!("cannot create startup shortcut: {e}");
    }
}

/// Build a pin for a dropped `.lnk`, `.exe` or `.url` (DK-42). `None` for anything else,
/// including shortcuts to folders or documents. Shortcuts are copied into Mindoms's data
/// folder, so unpinning them from the Windows taskbar later does not break the pin.
pub fn pin_for_file(path: &str) -> Option<PinnedApp> {
    let lower = path.to_lowercase();
    let stem = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if lower.ends_with(".exe") {
        return Some(PinnedApp {
            id: AppId::Exe(lower.clone()),
            target: path.to_owned(),
            name: apps::file_description(path).unwrap_or(stem),
            exe: Some(lower),
        });
    }
    if lower.ends_with(".url") {
        return Some(PinnedApp {
            id: AppId::Exe(lower),
            target: path.to_owned(),
            name: stem,
            exe: None,
        });
    }
    if !lower.ends_with(".lnk") {
        return None;
    }
    let sc = read_shortcut(path)?;
    let exe = sc.target.as_ref().map(|t| t.to_lowercase());
    if sc.aumid.is_none() && !exe.as_deref().is_some_and(|e| e.ends_with(".exe")) {
        return None;
    }
    if exe
        .as_deref()
        .is_some_and(|e| e.ends_with("\\explorer.exe"))
        && sc.args.is_empty()
    {
        return Some(PinnedApp {
            id: AppId::FileManager,
            target: String::new(),
            name: stem,
            exe,
        });
    }
    let copy = copy_shortcut(path, &stem).unwrap_or_else(|| path.to_owned());
    let id = match &sc.aumid {
        Some(a) => AppId::Aumid(a.to_lowercase()),
        None => AppId::Exe(exe.clone().unwrap_or_default()),
    };
    Some(PinnedApp {
        id,
        target: copy,
        name: stem,
        exe,
    })
}

fn copy_shortcut(path: &str, stem: &str) -> Option<String> {
    let dir = mindoms_common::paths::data_dir().join("shortcuts");
    std::fs::create_dir_all(&dir).ok()?;
    let mut dest = dir.join(format!("{stem}.lnk"));
    let mut n = 2;
    while dest.exists() {
        dest = dir.join(format!("{stem} {n}.lnk"));
        n += 1;
    }
    std::fs::copy(path, &dest).ok()?;
    Some(dest.to_string_lossy().into_owned())
}

/// First-run import of the Windows taskbar's pins (APP-04). The calling thread must have COM
/// initialized.
pub fn import_taskbar_pins() -> Vec<PinnedApp> {
    use mindoms_core::apps::pinned::{taskband_order, TaskbandPin};
    let Ok(appdata) = std::env::var("APPDATA") else {
        return Vec::new();
    };
    let dir = PathBuf::from(appdata)
        .join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
    let names: Vec<String> = std::fs::read_dir(&dir)
        .map(|it| {
            it.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.to_lowercase().ends_with(".lnk"))
                .collect()
        })
        .unwrap_or_default();
    let blob = read_taskband_favorites().unwrap_or_default();
    let mut out: Vec<PinnedApp> = Vec::new();
    for pin in taskband_order(&blob, &names) {
        let app = match pin {
            TaskbandPin::Shortcut(n) => pin_for_file(&dir.join(&n).to_string_lossy()),
            TaskbandPin::Aumid(a) => Some(PinnedApp {
                id: AppId::Aumid(a.to_lowercase()),
                target: format!("{APPS_FOLDER}{a}"),
                name: apps::aumid_display_name(&a).unwrap_or_else(|| a.clone()),
                exe: None,
            }),
        };
        if let Some(app) = app.filter(|a| a.id != AppId::FileManager) {
            if !out.iter().any(|o| o.id == app.id) {
                out.push(app);
            }
        }
    }
    out
}

fn read_taskband_favorites() -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
    let key = WideString::new("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Taskband");
    let val = WideString::new("Favorites");
    let mut size = 0u32;
    // SAFETY: size query, then a read into a buffer of that size.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_pcwstr(),
            val.as_pcwstr(),
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        )
        .ok()
        .ok()?;
        let mut buf = vec![0u8; size as usize];
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_pcwstr(),
            val.as_pcwstr(),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
        buf.truncate(size as usize);
        Some(buf)
    }
}

/// Shell parsing name used for an app's icon.
pub fn icon_source(id: &AppId, target: Option<&str>, exe: Option<&str>) -> String {
    match id {
        AppId::FileManager => file_manager_exe(),
        AppId::Aumid(a) => match target {
            Some(t) if !t.is_empty() => t.to_owned(),
            _ => format!("{APPS_FOLDER}{a}"),
        },
        AppId::Exe(e) => target
            .filter(|t| !t.is_empty())
            .or(exe)
            .unwrap_or(e)
            .to_owned(),
    }
}

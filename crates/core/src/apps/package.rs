//! Packaged (Microsoft Store) apps: package names, manifests and AUMIDs (APP-22, APP-23).

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use super::versioned_path::cmp_versions;

/// A package full name split into parts. Folder names under `WindowsApps` are full names:
/// `Name_Version_Arch_ResourceId_PublisherId`, e.g.
/// `Microsoft.WindowsCalculator_11.2405.2.0_x64__8wekyb3d8bbwe` (resource id empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFullName {
    pub name: String,
    pub version: Vec<u64>,
    pub arch: String,
    pub resource_id: String,
    pub publisher_id: String,
}

impl PackageFullName {
    pub fn parse(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split('_').collect();
        if parts.len() != 5 || parts[0].is_empty() || parts[4].is_empty() {
            return None;
        }
        let version: Option<Vec<u64>> = parts[1].split('.').map(|p| p.parse().ok()).collect();
        let version = version.filter(|v| !v.is_empty())?;
        Some(Self {
            name: parts[0].to_owned(),
            version,
            arch: parts[2].to_owned(),
            resource_id: parts[3].to_owned(),
            publisher_id: parts[4].to_owned(),
        })
    }

    /// Package family name: `Name_PublisherId`.
    pub fn family_name(&self) -> String {
        format!("{}_{}", self.name, self.publisher_id)
    }

    fn same_family_and_arch(&self, other: &Self) -> bool {
        self.name.eq_ignore_ascii_case(&other.name)
            && self.publisher_id.eq_ignore_ascii_case(&other.publisher_id)
            && self.arch.eq_ignore_ascii_case(&other.arch)
            && self.resource_id.eq_ignore_ascii_case(&other.resource_id)
    }
}

/// For an executable path inside `...\WindowsApps\<full name>\...`, return the package folder
/// and the path of the executable relative to it.
pub fn split_package_path(exe: &Path) -> Option<(PathBuf, PathBuf, PackageFullName)> {
    let comps: Vec<_> = exe.components().collect();
    let idx = comps.iter().position(|c| {
        c.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("WindowsApps")
    })?;
    let pkg_name = comps
        .get(idx + 1)?
        .as_os_str()
        .to_string_lossy()
        .into_owned();
    let full = PackageFullName::parse(&pkg_name)?;
    let folder: PathBuf = comps[..=idx + 1].iter().collect();
    let rel: PathBuf = comps[idx + 2..].iter().collect();
    if rel.as_os_str().is_empty() {
        return None;
    }
    Some((folder, rel, full))
}

/// One `<Application>` entry of an `AppxManifest.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestApp {
    pub id: String,
    pub executable: String,
}

fn attr(tag: &str, name: &str) -> Option<String> {
    // Find ` name="..."` (or single quotes) inside one start tag.
    let mut rest = tag;
    while let Some(p) = rest.find(name) {
        let before_ok = p > 0 && rest.as_bytes()[p - 1].is_ascii_whitespace();
        let after = &rest[p + name.len()..];
        let after_trim = after.trim_start();
        if before_ok && after_trim.starts_with('=') {
            let v = after_trim[1..].trim_start();
            let q = v.chars().next()?;
            if q == '"' || q == '\'' {
                let end = v[1..].find(q)?;
                return Some(xml_unescape(&v[1..1 + end]));
            }
        }
        rest = &rest[p + name.len()..];
    }
    None
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Read `<Application Id=".." Executable="..">` entries from manifest XML. A tiny scanner is
/// enough: the manifest schema puts both attributes on the `Application` start tag.
pub fn parse_manifest_apps(xml: &str) -> Vec<ManifestApp> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(p) = rest.find('<') {
        rest = &rest[p + 1..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        let name_end = tag
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(tag.len());
        let local = tag[..name_end].rsplit(':').next().unwrap_or("");
        if local == "Application" {
            if let (Some(id), Some(exe)) = (attr(tag, "Id"), attr(tag, "Executable")) {
                out.push(ManifestApp {
                    id,
                    executable: exe,
                });
            }
        }
        rest = &rest[end..];
    }
    out
}

/// The application id whose `Executable` matches `rel_exe` (case-insensitive, `/` or `\`).
pub fn app_id_for_executable(apps: &[ManifestApp], rel_exe: &Path) -> Option<String> {
    let want = rel_exe.to_string_lossy().replace('/', "\\").to_lowercase();
    apps.iter()
        .find(|a| a.executable.replace('/', "\\").to_lowercase() == want)
        .map(|a| a.id.clone())
}

/// AUMID for a packaged app: `<family name>!<application id>`.
pub fn aumid(family: &str, app_id: &str) -> String {
    format!("{family}!{app_id}")
}

/// After an update removed the pinned package folder, find the installed folder of the same
/// package (same name, publisher, architecture) with the highest version (APP-23 step 1).
pub fn find_current_package_folder(windows_apps: &Path, old: &PackageFullName) -> Option<PathBuf> {
    let mut best: Option<(Vec<u64>, PathBuf)> = None;
    for e in std::fs::read_dir(windows_apps).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(p) = PackageFullName::parse(&name) else {
            continue;
        };
        if !p.same_family_and_arch(old) {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|(v, _)| cmp_versions(&p.version, v) == Ordering::Greater)
        {
            best = Some((p.version, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

/// How to start a pinned packaged app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreLaunch {
    pub aumid: String,
    /// Set when the pin's path is stale and must be replaced and saved (APP-23 step 3).
    pub updated_exe: Option<PathBuf>,
}

/// Errors for [`resolve_store_launch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreLaunchError {
    NotAPackagePath,
    /// The package is not installed any more (APP-23 boundary: show "找不到该应用").
    NotInstalled,
    /// The manifest has no application for this executable.
    NoMatchingApplication,
}

/// Work out the AUMID for a pinned executable under `WindowsApps` (APP-22, APP-23).
/// `read_manifest` reads `AppxManifest.xml` from a package folder.
pub fn resolve_store_launch(
    exe: &Path,
    read_manifest: impl Fn(&Path) -> Option<String>,
) -> Result<StoreLaunch, StoreLaunchError> {
    let (folder, rel, full) = split_package_path(exe).ok_or(StoreLaunchError::NotAPackagePath)?;
    let (folder, updated) = match read_manifest(&folder) {
        Some(_) => (folder, None),
        None => {
            let windows_apps = folder.parent().ok_or(StoreLaunchError::NotInstalled)?;
            let cur = find_current_package_folder(windows_apps, &full)
                .ok_or(StoreLaunchError::NotInstalled)?;
            let new_exe = cur.join(&rel);
            (cur, Some(new_exe))
        }
    };
    let xml = read_manifest(&folder).ok_or(StoreLaunchError::NotInstalled)?;
    let apps = parse_manifest_apps(&xml);
    let id = app_id_for_executable(&apps, &rel).ok_or(StoreLaunchError::NoMatchingApplication)?;
    Ok(StoreLaunch {
        aumid: aumid(&full.family_name(), &id),
        updated_exe: updated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10">
  <Applications>
    <Application Id="Spotify" Executable="Spotify.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="Spotify" />
    </Application>
    <Application Id='Helper' Executable='bin\helper.exe'/>
  </Applications>
</Package>"#;

    #[test]
    fn parses_full_names() {
        let p =
            PackageFullName::parse("Microsoft.WindowsCalculator_11.2405.2.0_x64__8wekyb3d8bbwe")
                .unwrap();
        assert_eq!(p.name, "Microsoft.WindowsCalculator");
        assert_eq!(p.version, [11, 2405, 2, 0]);
        assert_eq!(p.arch, "x64");
        assert_eq!(p.resource_id, "");
        assert_eq!(p.family_name(), "Microsoft.WindowsCalculator_8wekyb3d8bbwe");
        assert!(PackageFullName::parse("notapackage").is_none());
    }

    #[test]
    fn parses_manifest() {
        let apps = parse_manifest_apps(MANIFEST);
        assert_eq!(apps.len(), 2);
        assert_eq!(
            app_id_for_executable(&apps, Path::new("SPOTIFY.EXE")).as_deref(),
            Some("Spotify")
        );
        assert_eq!(
            app_id_for_executable(&apps, Path::new("bin/helper.exe")).as_deref(),
            Some("Helper")
        );
    }

    // APP-23a: the pinned folder is gone; the current version is found, launched by its
    // non-default app id, and the pin is updated.
    #[test]
    fn stale_pin_is_resolved_to_current_version() {
        let d = tempfile::tempdir().unwrap();
        let wa = d.path().join("WindowsApps");
        let cur = wa.join("SpotifyAB.SpotifyMusic_1.250.0.0_x64__zpdnekdrzrea0");
        std::fs::create_dir_all(&cur).unwrap();
        std::fs::write(cur.join("AppxManifest.xml"), MANIFEST).unwrap();
        // Different arch must be ignored.
        std::fs::create_dir_all(wa.join("SpotifyAB.SpotifyMusic_9.0.0.0_arm64__zpdnekdrzrea0"))
            .unwrap();
        let old = wa.join("SpotifyAB.SpotifyMusic_1.200.0.0_x64__zpdnekdrzrea0/Spotify.exe");
        let read = |f: &Path| std::fs::read_to_string(f.join("AppxManifest.xml")).ok();
        let r = resolve_store_launch(&old, read).unwrap();
        assert_eq!(r.aumid, "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify");
        assert_eq!(r.updated_exe, Some(cur.join("Spotify.exe")));
    }

    // APP-23b boundary: uninstalled.
    #[test]
    fn uninstalled_package_is_reported() {
        let d = tempfile::tempdir().unwrap();
        let wa = d.path().join("WindowsApps");
        std::fs::create_dir_all(&wa).unwrap();
        let old = wa.join("A.B_1.0.0.0_x64__p/a.exe");
        let read = |f: &Path| std::fs::read_to_string(f.join("AppxManifest.xml")).ok();
        assert_eq!(
            resolve_store_launch(&old, read),
            Err(StoreLaunchError::NotInstalled)
        );
    }
}

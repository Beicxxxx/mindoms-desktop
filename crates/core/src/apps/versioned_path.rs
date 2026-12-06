//! Programs that install each update into a new versioned folder, e.g.
//! `App\app-1.2.3\App.exe` (APP-21).
//!
//! A directory segment containing `digits.digits` is a version segment. Sibling folders whose
//! names are equal after removing the version are versions of the same program. Versions compare
//! numerically, part by part. The dot before a file extension is not a version: only directory
//! segments are examined.

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};

/// A version segment split into its parts: `app-1.0.10` → prefix `app-`, `[1, 0, 10]`, suffix ``.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionSegment {
    pub prefix: String,
    pub version: Vec<u64>,
    pub suffix: String,
}

impl VersionSegment {
    /// The segment with the version removed; equal stems mean "same program".
    pub fn stem(&self) -> String {
        format!(
            "{}\u{0}{}",
            self.prefix.to_lowercase(),
            self.suffix.to_lowercase()
        )
    }
}

/// Parse the first `N.N(.N)*` run in `segment`.
pub fn parse_segment(segment: &str) -> Option<VersionSegment> {
    let b = segment.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            let mut parts = Vec::new();
            let mut j = i;
            loop {
                let ds = j;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j == ds {
                    break;
                }
                parts.push(segment[ds..j].parse::<u64>().unwrap_or(u64::MAX));
                if j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() {
                    j += 1;
                } else {
                    break;
                }
            }
            if parts.len() >= 2 {
                return Some(VersionSegment {
                    prefix: segment[..start].to_owned(),
                    version: parts,
                    suffix: segment[j..].to_owned(),
                });
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

/// Compare versions numerically; missing parts count as 0 (`1.0` == `1.0.0`).
pub fn cmp_versions(a: &[u64], b: &[u64]) -> Ordering {
    let n = a.len().max(b.len());
    for k in 0..n {
        let x = a.get(k).copied().unwrap_or(0);
        let y = b.get(k).copied().unwrap_or(0);
        match x.cmp(&y) {
            Ordering::Equal => continue,
            o => return o,
        }
    }
    Ordering::Equal
}

/// For every version segment in `path` (directories only), pick the sibling folder with the
/// highest version for which the rest of the path exists. Returns `None` when nothing changes.
pub fn resolve_latest(path: &Path) -> Option<PathBuf> {
    let comps: Vec<Component<'_>> = path.components().collect();
    if comps.len() < 2 {
        return None;
    }
    let mut current: PathBuf = path.to_path_buf();
    let mut changed = false;
    // Directory components only: everything except the last (file name).
    for idx in 0..comps.len() - 1 {
        let cur_comps: Vec<Component<'_>> = current.components().collect();
        let Component::Normal(seg) = cur_comps[idx] else {
            continue;
        };
        let seg = seg.to_string_lossy().into_owned();
        let Some(this) = parse_segment(&seg) else {
            continue;
        };
        let parent: PathBuf = cur_comps[..idx].iter().collect();
        let rest: PathBuf = cur_comps[idx + 1..].iter().collect();
        let Ok(entries) = std::fs::read_dir(&parent) else {
            continue;
        };
        let mut best: Option<(Vec<u64>, String)> = None;
        for e in entries.flatten() {
            if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(v) = parse_segment(&name) else {
                continue;
            };
            if v.stem() != this.stem() || !parent.join(&name).join(&rest).exists() {
                continue;
            }
            let better = match &best {
                None => true,
                Some((bv, _)) => cmp_versions(&v.version, bv) == Ordering::Greater,
            };
            if better {
                best = Some((v.version, name));
            }
        }
        if let Some((bv, name)) = best {
            if cmp_versions(&bv, &this.version) == Ordering::Greater {
                current = parent.join(name).join(rest);
                changed = true;
            }
        }
    }
    changed.then_some(current)
}

/// Whether `candidate` is a newer version of the same program as `pinned` (same path once all
/// version segments are removed, and at least one segment higher). Used when a running window's
/// executable should update a pin (APP-21).
pub fn is_newer_version_of(candidate: &Path, pinned: &Path) -> bool {
    let a: Vec<String> = candidate
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let b: Vec<String> = pinned
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let last = a.len() - 1;
    let mut newer = false;
    for k in 0..a.len() {
        if k == last {
            if !a[k].eq_ignore_ascii_case(&b[k]) {
                return false;
            }
            continue;
        }
        match (parse_segment(&a[k]), parse_segment(&b[k])) {
            (Some(x), Some(y)) if x.stem() == y.stem() => {
                match cmp_versions(&x.version, &y.version) {
                    Ordering::Greater => newer = true,
                    Ordering::Less => return false,
                    Ordering::Equal => {}
                }
            }
            _ => {
                if !a[k].eq_ignore_ascii_case(&b[k]) {
                    return false;
                }
            }
        }
    }
    newer
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_segments() {
        let s = parse_segment("app-1.0.10").unwrap();
        assert_eq!(s.prefix, "app-");
        assert_eq!(s.version, [1, 0, 10]);
        assert_eq!(s.suffix, "");
        assert!(parse_segment("cubase15").is_none());
        assert!(parse_segment("v2").is_none());
        let s = parse_segment("Thing 3.2 beta").unwrap();
        assert_eq!(s.version, [3, 2]);
        assert_eq!(s.suffix, " beta");
    }

    #[test]
    fn numeric_comparison() {
        assert_eq!(cmp_versions(&[1, 0, 10], &[1, 0, 9]), Ordering::Greater);
        assert_eq!(cmp_versions(&[1, 0], &[1, 0, 0]), Ordering::Equal);
    }

    fn make(root: &Path, rel: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }

    // APP-21a / APP-21b.
    #[test]
    fn picks_highest_existing_version() {
        let d = tempfile::tempdir().unwrap();
        make(d.path(), "X/app-1.0.9/x.exe");
        let old = d.path().join("X/app-1.0.9/x.exe");
        assert_eq!(resolve_latest(&old), None); // APP-21b
        make(d.path(), "X/app-1.0.10/x.exe");
        fs::create_dir_all(d.path().join("X/app-1.0.11")).unwrap(); // no x.exe inside
        assert_eq!(
            resolve_latest(&old),
            Some(d.path().join("X/app-1.0.10/x.exe"))
        );
    }

    #[test]
    fn extension_dot_is_not_a_version() {
        let d = tempfile::tempdir().unwrap();
        make(d.path(), "Steinberg/cubase15.exe");
        assert_eq!(
            resolve_latest(&d.path().join("Steinberg/cubase15.exe")),
            None
        );
    }

    #[test]
    fn newer_version_detection() {
        let a = Path::new("/p/X/app-1.0.10/x.exe");
        let b = Path::new("/p/X/app-1.0.9/x.exe");
        assert!(is_newer_version_of(a, b));
        assert!(!is_newer_version_of(b, a));
        assert!(!is_newer_version_of(Path::new("/p/X/app-1.0.10/y.exe"), b));
        assert!(!is_newer_version_of(Path::new("/p/Y/app-1.0.10/x.exe"), b));
    }
}

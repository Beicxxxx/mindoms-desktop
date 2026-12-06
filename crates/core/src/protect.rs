//! Protected folders that must never go to the Recycle Bin or be deleted (DK-40, P0X-01).
//!
//! This is the single implementation every delete entry point must call. The Windows side
//! supplies a [`PathEnv`] that normalizes paths (expands 8.3 names, resolves symbolic links and
//! junctions) and lists the protected folders as the system reports them right now.
//!
//! Only the folders themselves are protected; their contents can be deleted. A shortcut (`.lnk`)
//! that points at a protected folder is an ordinary file. When anything goes wrong while
//! checking, the item is treated as protected ("could not confirm it is safe").

/// System access needed by the check.
pub trait PathEnv {
    /// Final, real path of `path`: 8.3 names expanded, symlinks and junctions resolved.
    fn normalize(&self, path: &str) -> Result<String, String>;
    /// Every protected folder, already normalized where possible. Known folders must include
    /// both their current and their default location (DK-40: "旧位置和新位置都受保护").
    fn protected_folders(&self) -> Result<Vec<String>, String>;
}

/// The outcome for one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    /// The item is a protected folder.
    Protected,
    /// The check failed; the item is skipped to be safe.
    Unverifiable(String),
}

impl Verdict {
    pub fn may_delete(&self) -> bool {
        matches!(self, Verdict::Allowed)
    }
}

/// Canonical comparison key: no long-path or UNC prefix, backslashes, lower case, no trailing
/// separator (a drive root becomes `c:`).
pub fn comparison_key(path: &str) -> String {
    let mut s = path.trim().replace('/', "\\");
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_owned();
    } else if let Some(rest) = s.strip_prefix(r"\\.\") {
        s = rest.to_owned();
    }
    while s.len() > 1 && s.ends_with('\\') && !s.ends_with(r"\\") {
        s.pop();
    }
    s.to_lowercase()
}

/// Whether a key is the root of a drive (`c:`) or of a network share (`\\server\share`).
pub fn is_volume_root(key: &str) -> bool {
    let b = key.as_bytes();
    if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return true;
    }
    if let Some(rest) = key.strip_prefix(r"\\") {
        let parts: Vec<&str> = rest.split('\\').filter(|p| !p.is_empty()).collect();
        return parts.len() <= 2;
    }
    false
}

/// Check one path.
pub fn check(path: &str, env: &dyn PathEnv) -> Verdict {
    let raw = comparison_key(path);
    if raw.is_empty() {
        return Verdict::Unverifiable("empty path".into());
    }
    let real = match env.normalize(path) {
        Ok(p) => comparison_key(&p),
        Err(e) => return Verdict::Unverifiable(e),
    };
    if is_volume_root(&raw) || is_volume_root(&real) {
        return Verdict::Protected;
    }
    let protected = match env.protected_folders() {
        Ok(p) => p,
        Err(e) => return Verdict::Unverifiable(e),
    };
    for p in &protected {
        let k = comparison_key(p);
        if k == raw || k == real {
            return Verdict::Protected;
        }
    }
    Verdict::Allowed
}

/// Check many items (one delete operation). Returns the verdicts in input order.
pub fn check_all<'a>(paths: &'a [String], env: &dyn PathEnv) -> Vec<(&'a str, Verdict)> {
    paths.iter().map(|p| (p.as_str(), check(p, env))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct FakeEnv {
        links: HashMap<String, String>,
        protected: Vec<String>,
        fail_normalize: bool,
    }

    impl PathEnv for FakeEnv {
        fn normalize(&self, path: &str) -> Result<String, String> {
            if self.fail_normalize {
                return Err("GetFinalPathNameByHandle failed".into());
            }
            Ok(self
                .links
                .get(&comparison_key(path))
                .cloned()
                .unwrap_or_else(|| path.to_owned()))
        }
        fn protected_folders(&self) -> Result<Vec<String>, String> {
            Ok(self.protected.clone())
        }
    }

    fn env() -> FakeEnv {
        let protected = [
            r"C:\Users\Bei",
            r"C:\Users",
            r"C:\Users\Bei\Desktop",
            r"C:\Users\Bei\Documents", // default location, still protected
            r"D:\MyDocs",              // moved Documents (DK-40c)
            r"C:\Users\Bei\Downloads",
            r"C:\Users\Bei\OneDrive",
            r"C:\Users\Bei\AppData\Roaming",
            r"C:\Windows",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\ProgramData",
            r"C:\Users\Public",
        ]
        .map(String::from)
        .to_vec();
        let mut links = HashMap::new();
        // 8.3 short name of the home folder.
        links.insert(comparison_key(r"C:\Users\BEI~1"), r"C:\Users\Bei".into());
        // A junction on the desktop that points at Downloads (P0X-01a).
        links.insert(
            comparison_key(r"C:\Users\Bei\Desktop\dl-link"),
            r"\\?\C:\Users\Bei\Downloads".into(),
        );
        FakeEnv {
            links,
            protected,
            fail_normalize: false,
        }
    }

    #[test]
    fn keys() {
        assert_eq!(comparison_key(r"C:\"), "c:");
        assert_eq!(comparison_key(r"\\?\C:\Users\"), r"c:\users");
        assert_eq!(comparison_key(r"\\?\UNC\srv\share\x"), r"\\srv\share\x");
        assert_eq!(comparison_key("c:/users/bei/"), r"c:\users\bei");
        assert!(is_volume_root("d:"));
        assert!(is_volume_root(r"\\srv\share"));
        assert!(!is_volume_root(r"\\srv\share\x"));
    }

    // DK-40d, DK-40a, DK-40c and the junction case P0X-01a.
    #[test]
    fn protected_items_are_refused() {
        let e = env();
        for p in [
            r"C:\",
            r"E:\",
            r"c:\users\bei\",
            r"C:\Users\BEI~1",
            r"C:\Users\Bei\Downloads",
            r"D:\MyDocs",
            r"C:\Users\Bei\Documents",
            r"C:\Users\Bei\Desktop\dl-link",
            r"\\?\C:\Windows",
            r"\\nas\media",
        ] {
            assert_eq!(check(p, &e), Verdict::Protected, "{p}");
        }
    }

    // DK-40e / DK-40f: children are not protected; a .lnk pointing at Downloads is a file.
    #[test]
    fn children_and_shortcuts_are_allowed() {
        let e = env();
        for p in [
            r"C:\Users\Bei\Downloads\old",
            r"C:\Users\Bei\Desktop\Downloads.lnk",
            r"D:\MyDocs\a.txt",
            r"C:\Windows2",
        ] {
            assert_eq!(check(p, &e), Verdict::Allowed, "{p}");
        }
    }

    // P0X-01e: failure to normalize means "protected".
    #[test]
    fn errors_mean_protected() {
        let mut e = env();
        e.fail_normalize = true;
        let v = check(r"C:\Users\Bei\Downloads\old", &e);
        assert!(matches!(v, Verdict::Unverifiable(_)));
        assert!(!v.may_delete());
    }

    // DK-40b: mixed batch.
    #[test]
    fn batch_skips_only_protected() {
        let e = env();
        let items = vec![
            r"C:\Users\Bei\Downloads".to_owned(),
            r"C:\Users\Bei\Desktop\a.txt".to_owned(),
        ];
        let r = check_all(&items, &e);
        assert_eq!(r[0].1, Verdict::Protected);
        assert_eq!(r[1].1, Verdict::Allowed);
    }
}

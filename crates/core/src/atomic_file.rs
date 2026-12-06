//! Crash-safe file writes (COM-10, APP-20, M1 plan "设置与数据文件写入防损坏").
//!
//! The new content goes to a temporary file in the same directory, is flushed to disk, and then
//! replaces the target with a single rename. A reader therefore sees either the old file or the
//! new one, never half a file, even when the process is killed or power is lost mid-write.
//! On Windows, `std::fs::rename` uses `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`, which replaces
//! the target atomically on the same NTFS volume.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_path_for(target: &Path) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_owned());
    target.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()))
}

/// On Windows the replacing rename fails with "access denied" while another process (a
/// settings watcher, an antivirus scanner) has the target open for a moment. Retry briefly
/// instead of dropping the write.
fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut attempt = 0u64;
    loop {
        match fs::rename(from, to) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && attempt < 20 => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(5 * attempt));
            }
            r => return r,
        }
    }
}

/// Atomically replace `target` with `bytes`. Creates the parent directory when missing.
pub fn write(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = target.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir)?;
        }
    }
    let tmp = temp_path_for(target);
    let result = (|| {
        let mut f: File = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        rename_with_retry(&tmp, target)
    })();
    if result.is_err() {
        // PROTECT-CHECKED: removes only the temporary file this function just created.
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Remove temporary files that a killed writer left next to `target`.
pub fn clean_stale_temps(target: &Path) {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return;
    };
    let prefix = format!(".{}.", name.to_string_lossy());
    let Ok(entries) = fs::read_dir(if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    }) else {
        return;
    };
    for e in entries.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with(&prefix) && n.ends_with(".tmp") {
            // PROTECT-CHECKED: removes only Mindoms's own leftover temporary files.
            let _ = fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub").join("settings.toml");
        write(&p, b"a = 1").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"a = 1");
        write(&p, b"a = 2").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"a = 2");
        // No temporary files left behind.
        let left: Vec<_> = fs::read_dir(p.parent().unwrap()).unwrap().collect();
        assert_eq!(left.len(), 1);
    }

    #[test]
    fn stale_temps_are_cleaned() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.toml");
        fs::write(dir.path().join(".x.toml.123.0.tmp"), b"half").unwrap();
        fs::write(dir.path().join("other.tmp"), b"keep").unwrap();
        clean_stale_temps(&p);
        assert!(!dir.path().join(".x.toml.123.0.tmp").exists());
        assert!(dir.path().join("other.tmp").exists());
    }
}

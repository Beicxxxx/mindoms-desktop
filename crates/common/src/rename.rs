//! Renaming files without ever overwriting another one (P0X-02).

use std::path::Path;

use mindoms_core::rename::{plan, validate, NameError, RenamePlan};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

use crate::win::WideString;

#[derive(Debug, PartialEq, Eq)]
pub enum RenameError {
    Invalid(NameError),
    /// "名称“X”已被使用。请选择其他名称。"
    NameTaken(String),
    Other(String),
}

/// Rename `dir\old` to `dir\new`. Uses a rename that fails when the target exists (never
/// "replace existing"), so a file created by someone else between a check and the rename is
/// never overwritten.
pub fn rename_in(dir: &Path, old: &str, new: &str) -> Result<(), RenameError> {
    validate(new).map_err(RenameError::Invalid)?;
    let new_eff = mindoms_core::rename::effective_name(new);
    match plan(old, new) {
        RenamePlan::NoChange => return Ok(()),
        RenamePlan::CaseOnly | RenamePlan::NewName => {}
    }
    let from = WideString::new(dir.join(old));
    let to = WideString::new(dir.join(new_eff));
    // SAFETY: valid null-terminated paths; flags 0 = fail if the target exists.
    match unsafe { MoveFileExW(from.as_pcwstr(), to.as_pcwstr(), MOVE_FILE_FLAGS(0)) } {
        Ok(()) => Ok(()),
        Err(e)
            if e.code() == ERROR_ALREADY_EXISTS.to_hresult()
                || e.code() == ERROR_FILE_EXISTS.to_hresult() =>
        {
            Err(RenameError::NameTaken(new_eff.to_owned()))
        }
        Err(e) => Err(RenameError::Other(e.message())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // P0X-02a/b/c/f on a real NTFS directory.
    #[test]
    fn never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), b"A").unwrap();
        std::fs::write(d.path().join("b.txt"), b"B").unwrap();
        for target in ["a.txt", "A.TXT", "a.txt.", "a.txt "] {
            assert_eq!(
                rename_in(d.path(), "b.txt", target),
                Err(RenameError::NameTaken(
                    mindoms_core::rename::effective_name(target).into()
                )),
                "{target}"
            );
        }
        assert_eq!(std::fs::read(d.path().join("a.txt")).unwrap(), b"A");
        assert_eq!(std::fs::read(d.path().join("b.txt")).unwrap(), b"B");
        rename_in(d.path(), "a.txt", "A.txt").unwrap();
        let names: Vec<String> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.contains(&"A.txt".to_owned()));
        assert!(matches!(
            rename_in(d.path(), "b.txt", "CON"),
            Err(RenameError::Invalid(_))
        ));
    }
}

//! Rename rules (P0X-02): never overwrite, Windows name equivalence, reserved names.

/// Why a new name is not acceptable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    Empty,
    /// Contains one of `\ / : * ? " < > |` or a control character.
    InvalidChar(char),
    /// A reserved device name such as `CON` or `com1.txt`.
    Reserved(String),
    /// Only dots and spaces.
    OnlyDotsOrSpaces,
}

const RESERVED: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "com¹", "com²", "com³", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8",
    "lpt9", "lpt¹", "lpt²", "lpt³", "conin$", "conout$",
];

/// The name Windows will actually store: trailing spaces and dots removed.
pub fn effective_name(name: &str) -> &str {
    name.trim_end_matches([' ', '.'])
}

/// Validate a new file or folder name.
pub fn validate(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if let Some(c) = name.chars().find(|&c| {
        matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 32
    }) {
        return Err(NameError::InvalidChar(c));
    }
    let eff = effective_name(name);
    if eff.is_empty() {
        return Err(NameError::OnlyDotsOrSpaces);
    }
    let stem = eff.split('.').next().unwrap_or("").trim_end_matches(' ');
    if RESERVED.contains(&stem.to_lowercase().as_str()) {
        return Err(NameError::Reserved(stem.to_owned()));
    }
    Ok(())
}

/// Whether two names refer to the same entry on Windows: case-insensitive, ignoring trailing
/// spaces and dots.
pub fn same_entry(a: &str, b: &str) -> bool {
    let a = effective_name(a);
    let b = effective_name(b);
    a.chars()
        .flat_map(char::to_uppercase)
        .eq(b.chars().flat_map(char::to_uppercase))
}

/// What a rename request amounts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenamePlan {
    /// Nothing changes (same name exactly).
    NoChange,
    /// Only the case changes (`a.txt` → `A.txt`): allowed, never a conflict.
    CaseOnly,
    /// A different name: perform with a "fail if exists" rename and treat "already exists" as a
    /// conflict.
    NewName,
}

pub fn plan(old: &str, new: &str) -> RenamePlan {
    if old == effective_name(new) {
        RenamePlan::NoChange
    } else if same_entry(old, new) {
        RenamePlan::CaseOnly
    } else {
        RenamePlan::NewName
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // P0X-02f.
    #[test]
    fn invalid_names() {
        assert_eq!(validate("CON"), Err(NameError::Reserved("CON".into())));
        assert_eq!(validate("con.txt"), Err(NameError::Reserved("con".into())));
        assert_eq!(validate("a:b"), Err(NameError::InvalidChar(':')));
        assert_eq!(
            validate("LPT9.tar.gz"),
            Err(NameError::Reserved("LPT9".into()))
        );
        assert_eq!(validate(" . "), Err(NameError::OnlyDotsOrSpaces));
        assert_eq!(validate(""), Err(NameError::Empty));
        assert!(validate("console.txt").is_ok());
        assert!(validate("报告.txt").is_ok());
    }

    // P0X-02b.
    #[test]
    fn windows_equivalence() {
        assert!(same_entry("a.txt", "A.TXT"));
        assert!(same_entry("a.txt", "a.txt."));
        assert!(same_entry("a.txt", "a.txt "));
        assert!(same_entry("报告.txt", "报告.TXT"));
        assert!(!same_entry("a.txt", "b.txt"));
    }

    // P0X-02c.
    #[test]
    fn case_only_is_not_a_conflict() {
        assert_eq!(plan("a.txt", "A.txt"), RenamePlan::CaseOnly);
        assert_eq!(plan("a.txt", "a.txt"), RenamePlan::NoChange);
        assert_eq!(plan("a.txt", "a.txt."), RenamePlan::NoChange);
        assert_eq!(plan("b.txt", "a.txt"), RenamePlan::NewName);
    }
}

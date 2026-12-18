//! Operations that finish immediately.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Check a single path component typed by the user.
fn valid_name(name: &str) -> io::Result<()> {
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\'])
        || (cfg!(windows) && name.contains([':', '*', '?', '"', '<', '>', '|']));
    if bad {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name:?} is not a valid name"),
        ))
    } else {
        Ok(())
    }
}

/// Rename `path` within its directory. Case-only renames (`a.txt` to
/// `A.txt`) work on case-insensitive filesystems too.
pub fn rename(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    valid_name(new_name)?;
    let old_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let target = path.with_file_name(new_name);
    if old_name == new_name {
        return Ok(target);
    }
    let case_only = old_name.to_lowercase() == new_name.to_lowercase();
    if case_only {
        // Go through a temporary name so the filesystem sees two real renames.
        let tmp = path.with_file_name(format!("{new_name}.mytree-rename"));
        fs::rename(path, &tmp)?;
        fs::rename(&tmp, &target)?;
        return Ok(target);
    }
    if fs::symlink_metadata(&target).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{new_name} already exists"),
        ));
    }
    fs::rename(path, &target)?;
    Ok(target)
}

/// Create a directory (and any missing parents) inside `parent`. The name
/// may contain separators, e.g. `src/new/module`.
pub fn make_dir(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let parts: Vec<&str> = name.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "no folder name given",
        ));
    }
    for p in &parts {
        valid_name(p)?;
    }
    let target = parts
        .iter()
        .fold(parent.to_path_buf(), |acc, p| acc.join(p));
    if target.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{name} already exists"),
        ));
    }
    fs::create_dir_all(&target)?;
    Ok(target)
}

/// Open a file or folder with the system's default app, without waiting.
pub fn open_default(path: &Path) -> io::Result<()> {
    open::that_detached(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_rules() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a.txt");
        fs::write(&a, b"1").unwrap();
        fs::write(t.path().join("b.txt"), b"2").unwrap();

        assert_eq!(
            rename(&a, "b.txt").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(rename(&a, "x/y").is_err());
        assert!(rename(&a, "..").is_err());

        let c = rename(&a, "c.txt").unwrap();
        assert!(c.exists() && !a.exists());
        let upper = rename(&c, "C.txt").unwrap();
        let names: Vec<_> = fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(names.iter().any(|n| n == "C.txt"), "{names:?}");
        assert_eq!(fs::read(upper).unwrap(), b"1");
    }

    #[test]
    fn make_dir_nested_and_existing() {
        let t = tempfile::tempdir().unwrap();
        let d = make_dir(t.path(), "one/two").unwrap();
        assert!(d.is_dir());
        assert_eq!(
            make_dir(t.path(), "one").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(make_dir(t.path(), "").is_err());
        assert!(make_dir(t.path(), "//").is_err());
    }
}

//! The local disk.

use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use super::{Entry, EntryKind, Vfs};

#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFs;

impl Vfs for LocalFs {
    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        let mut out = Vec::new();
        for item in fs::read_dir(dir)? {
            // A single unreadable entry should not hide the rest of the folder.
            let Ok(item) = item else { continue };
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            out.push(match fs::symlink_metadata(&path) {
                Ok(meta) => entry_from(name, path, &meta),
                Err(_) => unreadable(name, path),
            });
        }
        Ok(out)
    }

    fn stat(&self, path: &Path) -> io::Result<Entry> {
        let meta = fs::symlink_metadata(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Ok(entry_from(name, path.to_path_buf(), &meta))
    }

    fn roots(&self) -> Vec<PathBuf> {
        platform_roots()
    }
}

fn entry_from(name: String, path: PathBuf, meta: &Metadata) -> Entry {
    let ft = meta.file_type();
    let kind = if ft.is_symlink() || is_junction(meta) {
        EntryKind::Symlink {
            to_dir: fs::metadata(&path).map(|m| m.is_dir()).unwrap_or(false),
        }
    } else if ft.is_dir() {
        EntryKind::Dir
    } else if ft.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    };
    Entry {
        hidden: is_hidden(&name, meta),
        readonly: meta.permissions().readonly(),
        size: if kind == EntryKind::File {
            meta.len()
        } else {
            0
        },
        modified: meta.modified().ok(),
        name,
        path,
        kind,
    }
}

fn unreadable(name: String, path: PathBuf) -> Entry {
    Entry {
        hidden: name.starts_with('.'),
        name,
        path,
        kind: EntryKind::Other,
        size: 0,
        modified: None,
        readonly: true,
    }
}

#[cfg(windows)]
mod win {
    use std::fs::Metadata;
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    pub fn hidden(meta: &Metadata) -> bool {
        meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
    }

    /// Junctions are reparse points that Rust does not report as symlinks.
    /// Treat them as links so a tree log does not descend into them.
    pub fn reparse_dir(meta: &Metadata) -> bool {
        meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
}

/// Dotfiles are hidden on every OS (so `.git` behaves the same everywhere);
/// on Windows the hidden attribute also counts.
#[cfg(windows)]
fn is_hidden(name: &str, meta: &Metadata) -> bool {
    name.starts_with('.') || win::hidden(meta)
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _meta: &Metadata) -> bool {
    name.starts_with('.')
}

#[cfg(windows)]
fn is_junction(meta: &Metadata) -> bool {
    win::reparse_dir(meta)
}

#[cfg(not(windows))]
fn is_junction(_meta: &Metadata) -> bool {
    false
}

#[cfg(windows)]
fn platform_roots() -> Vec<PathBuf> {
    (b'A'..=b'Z')
        .map(|l| PathBuf::from(format!("{}:\\", l as char)))
        .filter(|p| p.exists())
        .collect()
}

#[cfg(not(windows))]
fn platform_roots() -> Vec<PathBuf> {
    vec![PathBuf::from("/")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn lists_files_dirs_and_metadata() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a.txt"), b"hello").unwrap();
        fs::create_dir(tmp.path().join("sub")).unwrap();
        fs::write(tmp.path().join("日本語.md"), b"").unwrap();

        let mut entries = LocalFs.list(tmp.path()).unwrap();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a.txt", "sub", "日本語.md"]);
        assert_eq!(entries[0].kind, EntryKind::File);
        assert_eq!(entries[0].size, 5);
        assert!(entries[0].modified.is_some());
        assert_eq!(entries[1].kind, EntryKind::Dir);
        assert_eq!(entries[1].size, 0);
    }

    #[test]
    fn missing_dir_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(LocalFs.list(&tmp.path().join("nope")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn dotfiles_are_hidden_and_symlinks_detected() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join(".env"), b"").unwrap();
        fs::create_dir(tmp.path().join("real")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("real"), tmp.path().join("link")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("gone"), tmp.path().join("broken")).unwrap();

        let get = |n: &str| LocalFs.stat(&tmp.path().join(n)).unwrap();
        assert!(get(".env").hidden);
        assert_eq!(get("link").kind, EntryKind::Symlink { to_dir: true });
        assert_eq!(get("broken").kind, EntryKind::Symlink { to_dir: false });
    }

    #[test]
    fn has_at_least_one_root() {
        assert!(!LocalFs.roots().is_empty());
    }
}

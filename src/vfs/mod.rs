//! Virtual filesystem layer. Everything above this module talks to a [`Vfs`]
//! so archives and remote backends can slot in later without touching the
//! tree model or the UI.

mod local;

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub use local::LocalFs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    /// A symbolic link (or Windows junction). `to_dir` says whether it
    /// resolves to a directory; broken links resolve to `false`.
    Symlink {
        to_dir: bool,
    },
    /// Device, socket, pipe, or something we could not stat.
    Other,
}

/// One directory entry with the metadata the UI needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// File name for display. Non-UTF-8 names are converted lossily; use
    /// `path` for any filesystem operation.
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
    pub readonly: bool,
}

impl Entry {
    /// True for directories. Symlinks to directories are not followed when
    /// logging a tree (to avoid cycles), so they count as files here.
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Dir
    }

    /// The extension without the dot, or "" if none. Dotfiles such as
    /// `.gitignore` have no extension.
    pub fn extension(&self) -> &str {
        match self.name.rfind('.') {
            Some(0) | None => "",
            Some(i) => &self.name[i + 1..],
        }
    }
}

pub trait Vfs: Send + Sync {
    /// List a directory's entries in no particular order.
    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>>;
    /// Metadata for one path, without following a final symlink.
    fn stat(&self, path: &Path) -> io::Result<Entry>;
    /// Top-level starting points: `/` on Unix, available drive letters on Windows.
    fn roots(&self) -> Vec<PathBuf>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Entry {
        Entry {
            name: name.into(),
            path: PathBuf::from(name),
            kind: EntryKind::File,
            size: 0,
            modified: None,
            hidden: false,
            readonly: false,
        }
    }

    #[test]
    fn extension_rules() {
        assert_eq!(named("a.tar.gz").extension(), "gz");
        assert_eq!(named(".gitignore").extension(), "");
        assert_eq!(named("README").extension(), "");
        assert_eq!(named("trailing.").extension(), "");
    }
}

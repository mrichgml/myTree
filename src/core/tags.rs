//! Tagging. Tags are kept as full paths so they survive moving between
//! directories and can be acted on together from any view.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::filespec::Filespec;
use crate::vfs::Entry;

#[derive(Debug, Default, Clone)]
pub struct TagSet {
    paths: HashSet<PathBuf>,
}

impl TagSet {
    pub fn is_tagged(&self, path: &Path) -> bool {
        self.paths.contains(path)
    }

    pub fn tag(&mut self, path: &Path) {
        self.paths.insert(path.to_path_buf());
    }

    pub fn untag(&mut self, path: &Path) {
        self.paths.remove(path);
    }

    /// Flip one path; returns the new state.
    pub fn toggle(&mut self, path: &Path) -> bool {
        if self.paths.remove(path) {
            false
        } else {
            self.paths.insert(path.to_path_buf());
            true
        }
    }

    /// Tag every non-directory entry whose name matches the filespec.
    /// Returns how many were newly tagged.
    pub fn tag_matching<'a>(
        &mut self,
        entries: impl IntoIterator<Item = &'a Entry>,
        spec: &Filespec,
    ) -> usize {
        entries
            .into_iter()
            .filter(|e| !e.is_dir() && spec.matches(&e.name))
            .filter(|e| self.paths.insert(e.path.clone()))
            .count()
    }

    /// Untag every entry whose name matches. Returns how many were removed.
    pub fn untag_matching<'a>(
        &mut self,
        entries: impl IntoIterator<Item = &'a Entry>,
        spec: &Filespec,
    ) -> usize {
        entries
            .into_iter()
            .filter(|e| spec.matches(&e.name))
            .filter(|e| self.paths.remove(&e.path))
            .count()
    }

    /// Invert tags among the given (non-directory) entries.
    pub fn invert<'a>(&mut self, entries: impl IntoIterator<Item = &'a Entry>) {
        for e in entries.into_iter().filter(|e| !e.is_dir()) {
            self.toggle(&e.path);
        }
    }

    pub fn clear(&mut self) {
        self.paths.clear();
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Tagged paths in a stable order, for running commands on them.
    pub fn sorted(&self) -> Vec<&Path> {
        let mut v: Vec<&Path> = self.paths.iter().map(PathBuf::as_path).collect();
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::EntryKind;

    fn file(path: &str) -> Entry {
        let p = PathBuf::from(path);
        Entry {
            name: p.file_name().unwrap().to_string_lossy().into_owned(),
            path: p,
            kind: EntryKind::File,
            size: 0,
            modified: None,
            hidden: false,
            readonly: false,
        }
    }

    #[test]
    fn toggle_and_filespec_tagging_across_dirs() {
        let a = [file("/x/a.log"), file("/x/b.txt")];
        let b = [file("/y/c.log")];
        let mut tags = TagSet::default();
        assert_eq!(tags.tag_matching(&a, &Filespec::parse("*.log")), 1);
        assert_eq!(tags.tag_matching(&b, &Filespec::parse("*.log")), 1);
        assert_eq!(tags.tag_matching(&a, &Filespec::parse("*.log")), 0);
        assert_eq!(
            tags.sorted(),
            [Path::new("/x/a.log"), Path::new("/y/c.log")]
        );

        assert!(tags.toggle(Path::new("/x/b.txt")));
        assert!(!tags.toggle(Path::new("/x/b.txt")));

        tags.invert(&a);
        assert!(!tags.is_tagged(Path::new("/x/a.log")));
        assert!(tags.is_tagged(Path::new("/x/b.txt")));

        assert_eq!(tags.untag_matching(&b, &Filespec::all()), 1);
        assert_eq!(tags.len(), 1);
    }
}

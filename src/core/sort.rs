//! Sorting for file lists and tree children.

use std::cmp::Ordering;

use crate::vfs::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Extension,
    Size,
    Modified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortSpec {
    pub key: SortKey,
    pub descending: bool,
    /// Keep directories above files regardless of key.
    pub dirs_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            descending: false,
            dirs_first: true,
        }
    }
}

impl SortSpec {
    pub fn sort(&self, entries: &mut [Entry]) {
        entries.sort_by(|a, b| self.compare(a, b));
    }

    pub fn compare(&self, a: &Entry, b: &Entry) -> Ordering {
        if self.dirs_first && a.is_dir() != b.is_dir() {
            return if a.is_dir() {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let primary = match self.key {
            SortKey::Name => Ordering::Equal,
            SortKey::Extension => natural_cmp(a.extension(), b.extension()),
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Modified => a.modified.cmp(&b.modified),
        };
        // Name always breaks ties so the order is stable and predictable.
        let ord = primary.then_with(|| natural_cmp(&a.name, &b.name));
        if self.descending { ord.reverse() } else { ord }
    }
}

/// Case-insensitive "natural" order: digit runs compare by value, so
/// `file2` sorts before `file10`. Falls back to a case-sensitive comparison
/// so that distinct names never compare equal.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let na = take_digits(&mut ai);
                let nb = take_digits(&mut bi);
                // Compare by value without overflow: strip leading zeros, then
                // a longer run is larger, then compare digit by digit.
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

fn take_digits(it: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let mut s = String::new();
    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
        s.push(c);
        it.next();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::EntryKind;
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    fn e(name: &str, kind: EntryKind, size: u64, secs: u64) -> Entry {
        Entry {
            name: name.into(),
            path: PathBuf::from(name),
            kind,
            size,
            modified: Some(UNIX_EPOCH + Duration::from_secs(secs)),
            hidden: false,
            readonly: false,
        }
    }

    fn names(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "File2", "file1", "a", "B", "file02x", "file2"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            v,
            ["a", "B", "file1", "File2", "file2", "file02x", "file10"]
        );
    }

    #[test]
    fn huge_digit_runs_do_not_overflow() {
        assert_eq!(
            natural_cmp("x99999999999999999999999", "x100000000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn dirs_first_then_key() {
        let mut v = vec![
            e("big.txt", EntryKind::File, 900, 1),
            e("zdir", EntryKind::Dir, 0, 1),
            e("small.rs", EntryKind::File, 10, 3),
            e("adir", EntryKind::Dir, 0, 2),
        ];
        let mut spec = SortSpec {
            key: SortKey::Size,
            ..Default::default()
        };
        spec.sort(&mut v);
        assert_eq!(names(&v), ["adir", "zdir", "small.rs", "big.txt"]);

        spec.key = SortKey::Extension;
        spec.sort(&mut v);
        assert_eq!(names(&v), ["adir", "zdir", "small.rs", "big.txt"]);

        spec = SortSpec {
            key: SortKey::Modified,
            descending: true,
            dirs_first: false,
        };
        spec.sort(&mut v);
        assert_eq!(names(&v), ["small.rs", "adir", "zdir", "big.txt"]);
    }
}

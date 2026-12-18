//! Fuzzy find over everything already read into the tree.

use std::path::PathBuf;

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher};

use crate::core::tree::Tree;

/// Results shown at most; more would not fit on screen anyway.
pub const MAX_RESULTS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Path relative to the tree root, as shown and matched.
    pub rel: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Find {
    pub query: String,
    /// Indexes into `candidates`, best first.
    pub results: Vec<usize>,
    pub selected: usize,
    pub candidates: Vec<Hit>,
}

struct Candidate<'a>(usize, &'a str);

impl AsRef<str> for Candidate<'_> {
    fn as_ref(&self) -> &str {
        self.1
    }
}

impl Find {
    /// Collect every loaded directory and file (respecting the hidden setting).
    pub fn new(tree: &Tree) -> Self {
        let root = tree.root();
        let root_path = tree.node(root).entry.path.clone();
        let rel = |p: &std::path::Path| {
            p.strip_prefix(&root_path)
                .unwrap_or(p)
                .display()
                .to_string()
        };
        let mut candidates = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let node = tree.node(id);
            if id != root {
                candidates.push(Hit {
                    rel: rel(&node.entry.path),
                    path: node.entry.path.clone(),
                    is_dir: true,
                });
            }
            for f in tree.files(id) {
                candidates.push(Hit {
                    rel: rel(&f.path),
                    path: f.path.clone(),
                    is_dir: false,
                });
            }
            stack.extend(
                node.children
                    .iter()
                    .rev()
                    .copied()
                    .filter(|&c| tree.is_shown(c)),
            );
        }
        let mut find = Self {
            query: String::new(),
            results: Vec::new(),
            selected: 0,
            candidates,
        };
        find.update();
        find
    }

    /// Re-rank after the query changed.
    pub fn update(&mut self) {
        self.selected = 0;
        if self.query.trim().is_empty() {
            self.results = (0..self.candidates.len().min(MAX_RESULTS)).collect();
            return;
        }
        let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
        let pattern = Pattern::parse(&self.query, CaseMatching::Smart, Normalization::Smart);
        let items = self
            .candidates
            .iter()
            .enumerate()
            .map(|(i, h)| Candidate(i, &h.rel));
        self.results = pattern
            .match_list(items, &mut matcher)
            .into_iter()
            .take(MAX_RESULTS)
            .map(|(c, _)| c.0)
            .collect();
    }

    pub fn selected_hit(&self) -> Option<&Hit> {
        self.results
            .get(self.selected)
            .map(|&i| &self.candidates[i])
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.results.is_empty() {
            return;
        }
        let last = self.results.len() as isize - 1;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tree::tests::{fixture, open};

    #[test]
    fn finds_loaded_files_and_dirs_by_fuzzy_path() {
        let t = fixture();
        let mut tree = open(&t);
        tree.log_branch(tree.root(), |_| true);
        let mut f = Find::new(&tree);
        // a, a/b, c (hidden dir skipped), top.md, a/x.txt, a/b/deep.rs
        assert_eq!(f.candidates.len(), 6, "{:?}", f.candidates);
        f.query = "deep".into();
        f.update();
        assert_eq!(
            f.selected_hit().unwrap().path,
            t.path().join("a").join("b").join("deep.rs")
        );
        f.query = "abd".into(); // a/b/deep.rs by initials
        f.update();
        assert!(f.selected_hit().unwrap().rel.ends_with("deep.rs"));
        f.query = "zzzz".into();
        f.update();
        assert!(f.selected_hit().is_none());
        f.move_selection(1);
    }
}

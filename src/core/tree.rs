//! The directory tree. Directories are loaded lazily, one level at a time,
//! so a drive with millions of entries shows its first level instantly.
//! Each loaded node also keeps its (sorted) files for the file list.

use std::collections::HashMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use super::sort::SortSpec;
use crate::vfs::{Entry, EntryKind, Vfs};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    NotLoaded,
    Loaded,
    Failed(String),
}

#[derive(Debug)]
pub struct Node {
    pub entry: Entry,
    pub parent: Option<NodeId>,
    pub depth: usize,
    /// Child directories, sorted. Empty until loaded.
    pub children: Vec<NodeId>,
    /// Non-directory entries (files, symlinks, others), sorted.
    pub files: Vec<Entry>,
    pub state: LoadState,
    pub expanded: bool,
}

/// Totals for a logged subtree.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub dirs: usize,
    pub files: usize,
    pub bytes: u64,
    pub errors: usize,
}

pub struct Tree {
    vfs: Arc<dyn Vfs>,
    nodes: Vec<Node>,
    pub sort: SortSpec,
    pub show_hidden: bool,
}

impl Tree {
    /// Open a tree rooted at `path`, which must be a directory (or a link to one).
    pub fn open(vfs: Arc<dyn Vfs>, path: &Path) -> io::Result<Self> {
        let mut entry = vfs.stat(path)?;
        match entry.kind {
            EntryKind::Dir => {}
            EntryKind::Symlink { to_dir: true } => entry.kind = EntryKind::Dir,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::NotADirectory,
                    format!("{} is not a directory", path.display()),
                ));
            }
        }
        // Show the full path for the root rather than just its last component.
        entry.name = path.display().to_string();
        let root = Node {
            entry,
            parent: None,
            depth: 0,
            children: Vec::new(),
            files: Vec::new(),
            state: LoadState::NotLoaded,
            expanded: false,
        };
        Ok(Self {
            vfs,
            nodes: vec![root],
            sort: SortSpec::default(),
            show_hidden: false,
        })
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// The filesystem this tree reads from, for re-rooting.
    pub fn vfs(&self) -> Arc<dyn Vfs> {
        self.vfs.clone()
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    /// Number of directory nodes created so far (loaded or not).
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Read one directory level if not already loaded.
    pub fn load(&mut self, id: NodeId) {
        if self.nodes[id.0].state != LoadState::NotLoaded {
            return;
        }
        let path = self.nodes[id.0].entry.path.clone();
        let entries = match self.vfs.list(&path) {
            Ok(v) => v,
            Err(e) => {
                self.nodes[id.0].state = LoadState::Failed(e.to_string());
                return;
            }
        };
        let (mut dirs, mut files): (Vec<Entry>, Vec<Entry>) =
            entries.into_iter().partition(Entry::is_dir);
        self.sort.sort(&mut dirs);
        self.sort.sort(&mut files);

        let depth = self.nodes[id.0].depth + 1;
        let mut children = Vec::with_capacity(dirs.len());
        for entry in dirs {
            children.push(NodeId(self.nodes.len()));
            self.nodes.push(Node {
                entry,
                parent: Some(id),
                depth,
                children: Vec::new(),
                files: Vec::new(),
                state: LoadState::NotLoaded,
                expanded: false,
            });
        }
        let node = &mut self.nodes[id.0];
        node.children = children;
        node.files = files;
        node.state = LoadState::Loaded;
    }

    /// Re-read a loaded directory. Child directories that still exist keep
    /// their node (and so their expansion state and loaded subtree); ones that
    /// vanished are unlinked. Unloaded or failed nodes are simply loaded.
    pub fn reload(&mut self, id: NodeId) {
        if self.nodes[id.0].state != LoadState::Loaded {
            self.nodes[id.0].state = LoadState::NotLoaded;
            self.load(id);
            return;
        }
        let path = self.nodes[id.0].entry.path.clone();
        let entries = match self.vfs.list(&path) {
            Ok(v) => v,
            Err(e) => {
                let n = &mut self.nodes[id.0];
                n.state = LoadState::Failed(e.to_string());
                n.children.clear();
                n.files.clear();
                return;
            }
        };
        let (mut dirs, mut files): (Vec<Entry>, Vec<Entry>) =
            entries.into_iter().partition(Entry::is_dir);
        self.sort.sort(&mut dirs);
        self.sort.sort(&mut files);

        let mut existing: HashMap<String, NodeId> = self.nodes[id.0]
            .children
            .iter()
            .map(|&c| (self.nodes[c.0].entry.name.clone(), c))
            .collect();
        let depth = self.nodes[id.0].depth + 1;
        let mut children = Vec::with_capacity(dirs.len());
        for entry in dirs {
            match existing.remove(&entry.name) {
                Some(c) => {
                    self.nodes[c.0].entry = entry;
                    children.push(c);
                }
                None => {
                    children.push(NodeId(self.nodes.len()));
                    self.nodes.push(Node {
                        entry,
                        parent: Some(id),
                        depth,
                        children: Vec::new(),
                        files: Vec::new(),
                        state: LoadState::NotLoaded,
                        expanded: false,
                    });
                }
            }
        }
        let n = &mut self.nodes[id.0];
        n.children = children;
        n.files = files;
    }

    /// Re-sort every loaded node after `sort` changes.
    pub fn resort(&mut self) {
        let sort = self.sort;
        for i in 0..self.nodes.len() {
            let mut children = std::mem::take(&mut self.nodes[i].children);
            children.sort_by(|a, b| sort.compare(&self.nodes[a.0].entry, &self.nodes[b.0].entry));
            let n = &mut self.nodes[i];
            n.children = children;
            sort.sort(&mut n.files);
        }
    }

    /// Find a loaded child directory by name. Exact match first, then a
    /// case-insensitive one (Windows and macOS paths are case-insensitive).
    pub fn find_child(&self, id: NodeId, name: &str) -> Option<NodeId> {
        let kids = &self.nodes[id.0].children;
        kids.iter()
            .copied()
            .find(|&c| self.nodes[c.0].entry.name == name)
            .or_else(|| {
                kids.iter()
                    .copied()
                    .find(|&c| self.nodes[c.0].entry.name.eq_ignore_ascii_case(name))
            })
    }

    /// The node for `path` if it is already in the tree, without loading
    /// anything.
    pub fn find_loaded(&self, path: &Path) -> Option<NodeId> {
        let mut id = self.root();
        for name in relative_names(&self.nodes[0].entry.path, path)? {
            id = self.find_child(id, &name)?;
        }
        Some(id)
    }

    /// Load and expand the directories leading to `path` and return its node,
    /// or `None` if `path` is outside this tree or does not exist in it.
    pub fn locate(&mut self, path: &Path) -> Option<NodeId> {
        let names = relative_names(&self.nodes[0].entry.path, path)?;
        let mut id = self.root();
        for name in names {
            self.expand(id);
            id = self.find_child(id, &name)?;
        }
        self.load(id);
        Some(id)
    }

    pub fn expand(&mut self, id: NodeId) {
        self.load(id);
        self.nodes[id.0].expanded = true;
    }

    pub fn collapse(&mut self, id: NodeId) {
        self.nodes[id.0].expanded = false;
    }

    /// Whether a node may have children to show (unknown counts as yes).
    pub fn has_children(&self, id: NodeId) -> bool {
        let n = &self.nodes[id.0];
        match n.state {
            LoadState::NotLoaded => true,
            _ => n.children.iter().any(|&c| self.is_shown(c)),
        }
    }

    /// Whether a node passes the hidden-files setting.
    pub fn is_shown(&self, id: NodeId) -> bool {
        self.show_hidden || !self.nodes[id.0].entry.hidden
    }

    /// Directories visible in the tree pane, in display order.
    pub fn visible(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![self.root()];
        while let Some(id) = stack.pop() {
            out.push(id);
            let n = &self.nodes[id.0];
            if n.expanded {
                stack.extend(
                    n.children
                        .iter()
                        .rev()
                        .copied()
                        .filter(|&c| self.is_shown(c)),
                );
            }
        }
        out
    }

    /// Files of a directory as the file list should show them.
    pub fn files(&self, id: NodeId) -> impl Iterator<Item = &Entry> {
        let show_hidden = self.show_hidden;
        self.nodes[id.0]
            .files
            .iter()
            .filter(move |e| show_hidden || !e.hidden)
    }

    /// Load and expand every directory under `id`. `keep_going` is called
    /// after each directory with running totals of what this call has read
    /// so far; return `false` to stop early (for cancellation from the UI).
    /// Returns the totals for the whole loaded subtree.
    pub fn log_branch(&mut self, id: NodeId, mut keep_going: impl FnMut(&Stats) -> bool) -> Stats {
        // Running totals for progress are kept incrementally; recomputing
        // `stats` after every directory would make logging quadratic.
        let mut progress = Stats::default();
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            let was_loaded = self.nodes[cur.0].state != LoadState::NotLoaded;
            self.expand(cur);
            let n = &self.nodes[cur.0];
            if !was_loaded {
                progress.dirs += n.children.len();
                progress.files += n.files.len();
                progress.bytes += n.files.iter().map(|f| f.size).sum::<u64>();
                progress.errors += usize::from(matches!(n.state, LoadState::Failed(_)));
            }
            if !keep_going(&progress) {
                break;
            }
            stack.extend(self.nodes[cur.0].children.iter().rev().copied());
        }
        self.stats(id)
    }

    /// Totals over the already-loaded part of a subtree. Hidden entries are
    /// counted; directory-size questions should not depend on a view toggle.
    pub fn stats(&self, id: NodeId) -> Stats {
        let mut s = Stats::default();
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            let n = &self.nodes[cur.0];
            if cur != id {
                s.dirs += 1;
            }
            if matches!(n.state, LoadState::Failed(_)) {
                s.errors += 1;
            }
            s.files += n.files.len();
            s.bytes += n.files.iter().map(|f| f.size).sum::<u64>();
            stack.extend(n.children.iter().copied());
        }
        s
    }

    /// Every file under `id` that has been loaded, for branch view.
    pub fn branch_files(&self, id: NodeId) -> Vec<&Entry> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            out.extend(self.files(cur));
            stack.extend(
                self.nodes[cur.0]
                    .children
                    .iter()
                    .rev()
                    .copied()
                    .filter(|&c| self.is_shown(c)),
            );
        }
        out
    }
}

/// Resolve `.` and `..` without touching the disk, so `C:\\x\\a\\..\\b`
/// and `C:\\x\\b` name the same folder.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                // Never pop past the root or a drive prefix.
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Names leading from `base` down to `path`, or `None` if `path` is not
/// inside `base`. Windows and macOS compare names case-insensitively.
fn relative_names(base: &Path, path: &Path) -> Option<Vec<String>> {
    let base = normalize(base);
    let path = normalize(path);
    let mut b = base.components();
    let mut p = path.components();
    loop {
        match (b.next(), p.next()) {
            (None, None) => return Some(Vec::new()),
            (None, Some(first)) => {
                let mut names = vec![first.as_os_str().to_string_lossy().into_owned()];
                names.extend(p.map(|c| c.as_os_str().to_string_lossy().into_owned()));
                return Some(names);
            }
            (Some(_), None) => return None,
            (Some(x), Some(y)) => {
                let (x, y) = (
                    x.as_os_str().to_string_lossy(),
                    y.as_os_str().to_string_lossy(),
                );
                let same = if cfg!(any(windows, target_os = "macos")) {
                    x.to_lowercase() == y.to_lowercase()
                } else {
                    x == y
                };
                if !same {
                    return None;
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::vfs::LocalFs;
    use std::fs;

    /// root/
    ///   a/ x.txt (3 bytes)  b/ deep.rs (2 bytes)
    ///   .hidden/ secret
    ///   c/
    ///   top.md (1 byte)
    pub fn fixture() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let p = t.path();
        fs::create_dir_all(p.join("a/b")).unwrap();
        fs::create_dir(p.join("c")).unwrap();
        fs::create_dir(p.join(".hidden")).unwrap();
        fs::write(p.join("a/x.txt"), b"abc").unwrap();
        fs::write(p.join("a/b/deep.rs"), b"fn").unwrap();
        fs::write(p.join(".hidden/secret"), b"").unwrap();
        fs::write(p.join("top.md"), b"#").unwrap();
        t
    }

    pub fn open(t: &tempfile::TempDir) -> Tree {
        let mut tree = Tree::open(Arc::new(LocalFs), t.path()).unwrap();
        // Make hidden-ness independent of platform attributes.
        tree.show_hidden = false;
        tree
    }

    fn names(tree: &Tree, ids: &[NodeId]) -> Vec<String> {
        ids.iter()
            .skip(1)
            .map(|&i| tree.node(i).entry.name.clone())
            .collect()
    }

    #[test]
    fn lazy_expand_and_visible_order() {
        let t = fixture();
        let mut tree = open(&t);
        assert_eq!(tree.node_count(), 1);
        tree.expand(tree.root());
        let vis = tree.visible();
        assert_eq!(names(&tree, &vis), ["a", "c"]);
        let a = vis[1];
        tree.expand(a);
        let vis = tree.visible();
        assert_eq!(tree.node(*vis.last().unwrap()).entry.name, "c");
        assert_eq!(tree.node(vis[2]).entry.name, "b");
        assert_eq!(tree.node(vis[2]).depth, 2);
        assert_eq!(
            tree.files(a).map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["x.txt"]
        );

        tree.collapse(a);
        assert_eq!(tree.visible().len(), vis.len() - 1);
    }

    #[test]
    fn show_hidden_reveals_dotdirs() {
        let t = fixture();
        let mut tree = open(&t);
        tree.expand(tree.root());
        tree.show_hidden = true;
        assert!(names(&tree, &tree.visible()).contains(&".hidden".to_string()));
    }

    #[test]
    fn log_branch_counts_everything() {
        let t = fixture();
        let mut tree = open(&t);
        let s = tree.log_branch(tree.root(), |_| true);
        assert_eq!(
            s,
            Stats {
                dirs: 4,
                files: 4,
                bytes: 6,
                errors: 0
            }
        );
        let root_branch: Vec<_> = tree
            .branch_files(tree.root())
            .iter()
            .map(|e| e.name.clone())
            .collect();
        assert_eq!(root_branch, ["top.md", "x.txt", "deep.rs"]);
    }

    #[test]
    fn log_branch_can_be_cancelled() {
        let t = fixture();
        let mut tree = open(&t);
        let mut calls = 0;
        tree.log_branch(tree.root(), |_| {
            calls += 1;
            false
        });
        assert_eq!(calls, 1);
        let root = tree.node(tree.root());
        assert_eq!(root.state, LoadState::Loaded);
        assert!(
            root.children
                .iter()
                .all(|&c| tree.node(c).state == LoadState::NotLoaded)
        );
    }

    #[test]
    fn opening_a_file_or_missing_path_fails() {
        let t = fixture();
        assert!(Tree::open(Arc::new(LocalFs), &t.path().join("top.md")).is_err());
        assert!(Tree::open(Arc::new(LocalFs), &t.path().join("missing")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_dir_is_marked_failed() {
        use std::os::unix::fs::PermissionsExt;
        let t = fixture();
        let locked = t.path().join("c");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Superusers ignore permissions; only assert when the lock took effect.
        let locked_out = fs::read_dir(&locked).is_err();
        let mut tree = open(&t);
        let s = tree.log_branch(tree.root(), |_| true);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if locked_out {
            assert_eq!(s.errors, 1);
        }
    }

    #[test]
    fn reload_keeps_expanded_children_and_sees_changes() {
        let t = fixture();
        let mut tree = open(&t);
        let a = tree
            .locate(&t.path().join("a/b"))
            .and_then(|b| tree.node(b).parent)
            .unwrap();
        assert!(tree.node(a).expanded);
        fs::create_dir(t.path().join("new")).unwrap();
        fs::remove_dir_all(t.path().join("c")).unwrap();
        fs::write(t.path().join("added.txt"), b"").unwrap();
        tree.reload(tree.root());
        let root = tree.node(tree.root());
        let names: Vec<_> = root
            .children
            .iter()
            .map(|&c| tree.node(c).entry.name.as_str())
            .collect();
        assert!(names.contains(&"new") && !names.contains(&"c"));
        assert!(root.children.contains(&a), "existing node reused");
        assert!(tree.node(a).expanded);
        assert!(root.files.iter().any(|f| f.name == "added.txt"));
    }

    #[test]
    fn locate_and_resort() {
        let t = fixture();
        let mut tree = open(&t);
        let b = tree.locate(&t.path().join("a").join("b")).unwrap();
        assert_eq!(tree.node(b).entry.name, "b");
        assert_eq!(tree.node(b).state, LoadState::Loaded);
        assert!(tree.locate(&t.path().join("missing")).is_none());
        assert!(tree.locate(Path::new("/definitely/elsewhere")).is_none());
        assert_eq!(tree.locate(t.path()), Some(tree.root()));

        tree.sort.descending = true;
        tree.resort();
        let root = tree.node(tree.root());
        assert_eq!(
            tree.node(*root.children.last().unwrap()).entry.name,
            ".hidden"
        );
    }

    #[test]
    fn lookups_resolve_dot_dot() {
        let t = fixture();
        let mut tree = open(&t);
        let b = tree.locate(&t.path().join("a").join("b")).unwrap();
        let odd = t.path().join("c").join("..").join("a").join(".").join("b");
        assert_eq!(tree.find_loaded(&odd), Some(b));
        assert_eq!(tree.locate(&odd), Some(b));
        assert_eq!(normalize(Path::new("/x/../../y")), PathBuf::from("/y"));
    }
}

//! Navigation state and command dispatch for the tree and file list. The UI
//! (phase 2) renders from this and forwards commands to [`Navigator::apply`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::filespec::Filespec;
use super::sort::SortKey;
use super::tags::TagSet;
use super::tree::{NodeId, Tree};
use crate::command::Command;
use crate::vfs::{Entry, EntryKind, Vfs};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Tree,
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Handled,
    Quit,
    /// Not a navigation command; the caller (UI, job runner) handles it.
    Unhandled(Command),
}

pub struct Navigator {
    pub tree: Tree,
    pub tags: TagSet,
    pub filter: Filespec,
    pub focus: Focus,
    /// Rows moved by PageUp/PageDown; the UI sets this from the pane height.
    pub page: usize,
    /// Show every file under the current directory in one flat list.
    pub branch_view: bool,
    /// Two-panel layout: the file list also shows `..` and child folders.
    pub panel: bool,
    cursor: NodeId,
    file_cursor: usize,
    /// Parent folder shown as `..` in panel mode, if this directory has one.
    up: Option<Entry>,
}

impl Navigator {
    pub fn new(mut tree: Tree) -> Self {
        let root = tree.root();
        tree.expand(root);
        Self {
            tree,
            tags: TagSet::default(),
            filter: Filespec::all(),
            focus: Focus::Tree,
            page: 20,
            branch_view: false,
            panel: false,
            cursor: root,
            file_cursor: 0,
            up: None,
        }
    }

    pub fn cursor(&self) -> NodeId {
        self.cursor
    }

    pub fn file_cursor(&self) -> usize {
        self.file_cursor
    }

    pub fn current_dir(&self) -> &Path {
        &self.tree.node(self.cursor).entry.path
    }

    /// Files of the current directory (or the whole branch, in branch view)
    /// after the filter. In panel mode the list is `..`, then child folders
    /// (unfiltered), then the filtered files.
    pub fn files(&self) -> Vec<&Entry> {
        let keep = |e: &&Entry| self.filter.matches(&e.name);
        if self.branch_view {
            self.tree
                .branch_files(self.cursor)
                .into_iter()
                .filter(keep)
                .collect()
        } else if self.panel {
            let mut out = Vec::new();
            if let Some(up) = &self.up {
                out.push(up);
            }
            for id in self.visible_children(self.cursor) {
                out.push(&self.tree.node(id).entry);
            }
            out.extend(self.tree.files(self.cursor).filter(keep));
            out
        } else {
            self.tree.files(self.cursor).filter(keep).collect()
        }
    }

    pub fn current_file(&self) -> Option<&Entry> {
        self.files().get(self.file_cursor).copied()
    }

    pub fn apply(&mut self, cmd: Command) -> Outcome {
        use Command::*;
        // Panel mode remaps a few keys before the tree-oriented match below.
        if self.panel {
            match cmd {
                SwitchPane => return Outcome::Unhandled(SwitchPane),
                Expand | ToggleExpand => return self.panel_open(cmd),
                Collapse => return self.panel_up(),
                LogBranch => {
                    self.tree.log_branch(self.cursor, |_| true);
                    return Outcome::Handled;
                }
                ToggleTag => {
                    self.panel_toggle_tag();
                    return Outcome::Handled;
                }
                TagAll | UntagAll | InvertTags => {
                    self.panel_tag_command(cmd);
                    return Outcome::Handled;
                }
                _ => {}
            }
        }
        match cmd {
            Quit => return Outcome::Quit,
            SwitchPane => {
                self.focus = match self.focus {
                    Focus::Tree => Focus::Files,
                    Focus::Files => Focus::Tree,
                }
            }
            ToggleHidden => {
                self.tree.show_hidden = !self.tree.show_hidden;
                self.reveal_cursor();
                self.clamp_file_cursor();
            }
            CursorUp | CursorDown | PageUp | PageDown | CursorTop | CursorBottom => {
                self.move_cursor(cmd)
            }
            Expand | Collapse | ToggleExpand | LogBranch if self.focus == Focus::Tree => {
                self.tree_command(cmd)
            }
            ToggleTag | TagAll | UntagAll | InvertTags => self.tag_command(cmd),
            BranchView => {
                self.branch_view = !self.branch_view;
                if self.branch_view {
                    // Branch view lists everything below, so read it all.
                    self.tree.log_branch(self.cursor, |_| true);
                }
                self.file_cursor = 0;
            }
            CycleSort => {
                self.tree.sort.key = match self.tree.sort.key {
                    SortKey::Name => SortKey::Extension,
                    SortKey::Extension => SortKey::Size,
                    SortKey::Size => SortKey::Modified,
                    SortKey::Modified => SortKey::Name,
                };
                // Size and date read best largest/newest first.
                self.tree.sort.descending =
                    matches!(self.tree.sort.key, SortKey::Size | SortKey::Modified);
                self.tree.resort();
            }
            Refresh => {
                self.tree.reload(self.cursor);
                self.reveal_cursor();
                self.clamp_file_cursor();
            }
            other => return Outcome::Unhandled(other),
        }
        Outcome::Handled
    }

    fn move_cursor(&mut self, cmd: Command) {
        let len = match self.focus {
            Focus::Tree => self.tree.visible().len(),
            Focus::Files => self.files().len(),
        };
        let cur = match self.focus {
            Focus::Tree => self.tree_index(),
            Focus::Files => self.file_cursor,
        };
        let last = len.saturating_sub(1);
        let next = match cmd {
            Command::CursorUp => cur.saturating_sub(1),
            Command::CursorDown => (cur + 1).min(last),
            Command::PageUp => cur.saturating_sub(self.page.max(1)),
            Command::PageDown => (cur + self.page.max(1)).min(last),
            Command::CursorTop => 0,
            Command::CursorBottom => last,
            _ => cur,
        };
        match self.focus {
            Focus::Tree => {
                let visible = self.tree.visible();
                self.select_dir(visible[next]);
            }
            Focus::Files => self.file_cursor = next,
        }
    }

    fn tree_command(&mut self, cmd: Command) {
        let id = self.cursor;
        let expanded = self.tree.node(id).expanded;
        match cmd {
            Command::Expand if !expanded => self.tree.expand(id),
            Command::Expand => {
                if let Some(&child) = self.visible_children(id).first() {
                    self.select_dir(child);
                }
            }
            Command::Collapse if expanded && id != self.tree.root() => self.tree.collapse(id),
            Command::Collapse => {
                if let Some(parent) = self.tree.node(id).parent {
                    self.select_dir(parent);
                }
            }
            Command::ToggleExpand if expanded => self.tree.collapse(id),
            Command::ToggleExpand => self.tree.expand(id),
            // The UI will run this as a cancellable background job; the
            // headless model just does it inline.
            Command::LogBranch => {
                self.tree.log_branch(id, |_| true);
            }
            _ => {}
        }
    }

    fn tag_command(&mut self, cmd: Command) {
        match cmd {
            Command::ToggleTag => {
                let target = match self.focus {
                    Focus::Files => self.current_file().map(|e| e.path.clone()),
                    // In the tree pane, tagging acts on the directory's files.
                    Focus::Tree => None,
                };
                match target {
                    Some(path) => {
                        self.tags.toggle(&path);
                        // Advance so repeated presses tag a run of files.
                        self.file_cursor =
                            (self.file_cursor + 1).min(self.files().len().saturating_sub(1));
                    }
                    None if self.focus == Focus::Tree => {
                        let files: Vec<Entry> = self.files().into_iter().cloned().collect();
                        // Tag the directory's files; if they all were, untag them.
                        if self.tags.tag_matching(&files, &Filespec::all()) == 0 {
                            self.tags.untag_matching(&files, &Filespec::all());
                        }
                    }
                    None => {}
                }
            }
            Command::TagAll | Command::UntagAll | Command::InvertTags => {
                let files: Vec<Entry> = self.files().into_iter().cloned().collect();
                match cmd {
                    Command::TagAll => {
                        self.tags.tag_matching(&files, &Filespec::all());
                    }
                    Command::UntagAll => {
                        self.tags.untag_matching(&files, &Filespec::all());
                    }
                    _ => self.tags.invert(&files),
                }
            }
            _ => {}
        }
    }

    /// Select a row of the tree pane by its index among visible directories
    /// (used for mouse clicks). Out-of-range indexes are ignored.
    pub fn select_tree_row(&mut self, index: usize) {
        if let Some(&id) = self.tree.visible().get(index) {
            self.focus = Focus::Tree;
            self.select_dir(id);
        }
    }

    /// Select a row of the file list (used for mouse clicks).
    pub fn select_file_row(&mut self, index: usize) {
        if index < self.files().len() {
            self.focus = Focus::Files;
            self.file_cursor = index;
        }
    }

    /// Index of the cursor among the tree pane's visible rows.
    pub fn tree_row(&self) -> usize {
        self.tree_index()
    }

    /// Set the filter for the file list (empty string shows everything).
    pub fn set_filter(&mut self, spec: &str) {
        self.filter = Filespec::parse(spec);
        self.clamp_file_cursor();
    }

    /// Tag files in the current directory matching a filespec.
    /// Directories and `..` are never tagged this way.
    pub fn tag_by_spec(&mut self, spec: &str) -> usize {
        let files = self.plain_files();
        self.tags.tag_matching(&files, &Filespec::parse(spec))
    }

    /// Switch between the tree view and the two-panel listing.
    pub fn set_panel(&mut self, on: bool) {
        self.panel = on;
        self.focus = if on { Focus::Files } else { Focus::Tree };
        self.file_cursor = 0;
        self.refresh_up();
    }

    /// Jump to a directory. Inside the current tree it expands the way
    /// there; elsewhere it opens a new tree rooted at `path`. Tags are kept.
    pub fn go_to(&mut self, vfs: Arc<dyn Vfs>, path: &Path) -> io::Result<()> {
        let path = super::tree::normalize(&std::path::absolute(path)?);
        if let Some(id) = self.tree.locate(&path) {
            self.select_dir(id);
            self.focus = if self.panel {
                Focus::Files
            } else {
                Focus::Tree
            };
            return Ok(());
        }
        let mut tree = Tree::open(vfs, &path)?;
        tree.sort = self.tree.sort;
        tree.show_hidden = self.tree.show_hidden;
        let tags = std::mem::take(&mut self.tags);
        let panel = self.panel;
        *self = Navigator {
            tags,
            filter: self.filter.clone(),
            page: self.page,
            panel,
            focus: if panel { Focus::Files } else { Focus::Tree },
            ..Navigator::new(tree)
        };
        self.refresh_up();
        Ok(())
    }

    /// Re-read the directories containing (or being) these paths, if they
    /// are in the tree, after a file operation changed them.
    pub fn refresh_paths<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        let mut ids = Vec::new();
        for p in paths {
            for candidate in [Some(p), p.parent()].into_iter().flatten() {
                if let Some(id) = self.tree.find_loaded(candidate)
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
        }
        for id in ids {
            self.tree.reload(id);
        }
        self.reveal_cursor();
        self.clamp_file_cursor();
    }

    /// Select a directory by path if it is in the tree (loading the way).
    pub fn select_path(&mut self, path: &Path) -> bool {
        match self.tree.locate(path) {
            Some(id) => {
                self.select_dir(id);
                true
            }
            None => false,
        }
    }

    /// Put the file cursor on the file with this path, if listed.
    pub fn select_file(&mut self, path: &Path) {
        if let Some(i) = self.files().iter().position(|e| e.path == path) {
            self.file_cursor = i;
        }
    }

    /// The root of the current tree.
    pub fn root_path(&self) -> PathBuf {
        self.tree.node(self.tree.root()).entry.path.clone()
    }

    fn select_dir(&mut self, id: NodeId) {
        if id != self.cursor {
            self.cursor = id;
            self.file_cursor = 0;
        }
        // Load the level so the file list has something to show.
        self.tree.load(id);
        self.refresh_up();
    }

    /// Keep the `..` row in sync with the cursor directory.
    fn refresh_up(&mut self) {
        self.up = self.parent_dir().map(|path| Entry {
            name: "..".into(),
            path,
            kind: EntryKind::Dir,
            size: 0,
            modified: None,
            hidden: false,
            readonly: false,
        });
    }

    /// Parent of the cursor directory: the parent node, or `path.parent()`
    /// at the tree root. `None` at a filesystem root.
    fn parent_dir(&self) -> Option<PathBuf> {
        match self.tree.node(self.cursor).parent {
            Some(p) => Some(self.tree.node(p).entry.path.clone()),
            None => self.current_dir().parent().map(Path::to_path_buf),
        }
    }

    fn is_up(e: &Entry) -> bool {
        e.name == ".."
    }

    /// Files the bulk-tag commands act on: never directories or `..`.
    fn plain_files(&self) -> Vec<Entry> {
        self.files()
            .into_iter()
            .filter(|e| !e.is_dir() && !Self::is_up(e))
            .cloned()
            .collect()
    }

    /// Enter / Right in panel mode: `..` goes up, a folder is entered (and
    /// the tree node expanded so a later tree view shows the path), a file
    /// is opened on Enter and ignored on Expand.
    fn panel_open(&mut self, cmd: Command) -> Outcome {
        let Some(entry) = self.current_file().cloned() else {
            return Outcome::Handled;
        };
        if Self::is_up(&entry) {
            return self.panel_up();
        }
        if entry.is_dir() {
            self.tree.expand(self.cursor);
            if let Some(child) = self.tree.find_child(self.cursor, &entry.name) {
                self.select_dir(child);
            }
            return Outcome::Handled;
        }
        if cmd == Command::ToggleExpand {
            Outcome::Unhandled(Command::Open)
        } else {
            Outcome::Handled
        }
    }

    /// Leave the current folder. Inside the tree, select the parent and put
    /// the file cursor on the folder we came from. At the tree root, re-root
    /// to the parent path so the user can keep walking up.
    fn panel_up(&mut self) -> Outcome {
        let came_from = self.current_dir().to_path_buf();
        if let Some(parent) = self.tree.node(self.cursor).parent {
            self.select_dir(parent);
            self.select_file(&came_from);
            return Outcome::Handled;
        }
        let Some(parent) = came_from.parent().map(Path::to_path_buf) else {
            return Outcome::Handled;
        };
        if self.go_to(self.tree.vfs(), &parent).is_ok() {
            self.select_file(&came_from);
        }
        Outcome::Handled
    }

    fn panel_toggle_tag(&mut self) {
        let Some(entry) = self.current_file().cloned() else {
            return;
        };
        // The parent row is not a real item in this folder.
        if Self::is_up(&entry) {
            return;
        }
        self.tags.toggle(&entry.path);
        self.file_cursor = (self.file_cursor + 1).min(self.files().len().saturating_sub(1));
    }

    fn panel_tag_command(&mut self, cmd: Command) {
        let files = self.plain_files();
        match cmd {
            Command::TagAll => {
                self.tags.tag_matching(&files, &Filespec::all());
            }
            Command::UntagAll => {
                self.tags.untag_matching(&files, &Filespec::all());
            }
            _ => self.tags.invert(&files),
        }
    }

    fn tree_index(&self) -> usize {
        self.tree
            .visible()
            .iter()
            .position(|&i| i == self.cursor)
            .unwrap_or(0)
    }

    fn visible_children(&self, id: NodeId) -> Vec<NodeId> {
        let n = self.tree.node(id);
        n.children
            .iter()
            .copied()
            .filter(|&c| self.tree.show_hidden || !self.tree.node(c).entry.hidden)
            .collect()
    }

    /// After hiding entries, move the cursor up to its nearest visible ancestor.
    fn reveal_cursor(&mut self) {
        let visible = self.tree.visible();
        let mut id = self.cursor;
        while !visible.contains(&id) {
            match self.tree.node(id).parent {
                Some(p) => id = p,
                None => break,
            }
        }
        self.select_dir(id);
    }

    fn clamp_file_cursor(&mut self) {
        self.file_cursor = self.file_cursor.min(self.files().len().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tree::tests::{fixture, open};

    fn name(nav: &Navigator) -> String {
        nav.tree.node(nav.cursor()).entry.name.clone()
    }

    #[test]
    fn tree_navigation() {
        let t = fixture();
        let mut nav = Navigator::new(open(&t));
        assert_eq!(nav.apply(Command::CursorDown), Outcome::Handled);
        assert_eq!(name(&nav), "a");
        nav.apply(Command::Expand); // expands a
        nav.apply(Command::Expand); // moves to b
        assert_eq!(name(&nav), "b");
        nav.apply(Command::Collapse); // b not expanded -> parent
        assert_eq!(name(&nav), "a");
        nav.apply(Command::CursorBottom);
        assert_eq!(name(&nav), "c");
        nav.apply(Command::PageUp);
        assert_eq!(nav.cursor(), nav.tree.root());
        nav.apply(Command::CursorUp);
        assert_eq!(nav.cursor(), nav.tree.root());
        assert_eq!(nav.apply(Command::Quit), Outcome::Quit);
        assert_eq!(nav.apply(Command::Copy), Outcome::Unhandled(Command::Copy));
    }

    #[test]
    fn hiding_moves_cursor_out_of_hidden_dir() {
        let t = fixture();
        let mut nav = Navigator::new(open(&t));
        nav.apply(Command::ToggleHidden);
        while name(&nav) != ".hidden" {
            nav.apply(Command::CursorDown);
        }
        nav.apply(Command::ToggleHidden);
        assert_eq!(nav.cursor(), nav.tree.root());
    }

    #[test]
    fn file_list_tagging_and_filter() {
        let t = fixture();
        let mut nav = Navigator::new(open(&t));
        nav.apply(Command::LogBranch);
        nav.apply(Command::CursorDown); // a
        nav.apply(Command::SwitchPane);
        assert_eq!(nav.current_file().unwrap().name, "x.txt");
        nav.apply(Command::ToggleTag);
        assert_eq!(nav.tags.len(), 1);

        nav.apply(Command::SwitchPane);
        nav.apply(Command::CursorUp); // root: top.md
        nav.set_filter("*.rs");
        assert!(nav.files().is_empty());
        nav.set_filter("");
        nav.apply(Command::TagAll);
        assert_eq!(nav.tags.len(), 2, "tags persist across directories");
        nav.apply(Command::InvertTags);
        assert_eq!(nav.tags.len(), 1);
        assert_eq!(nav.tag_by_spec("*.md"), 1);
    }

    #[test]
    fn branch_view_sort_and_go_to() {
        use crate::vfs::LocalFs;
        let t = fixture();
        let mut nav = Navigator::new(open(&t));
        nav.apply(Command::BranchView);
        let names: Vec<_> = nav.files().iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, ["top.md", "x.txt", "deep.rs"]);
        nav.apply(Command::BranchView);
        assert_eq!(nav.files().len(), 1);

        nav.apply(Command::CycleSort);
        assert_eq!(nav.tree.sort.key, SortKey::Extension);

        nav.go_to(Arc::new(LocalFs), &t.path().join("a/b")).unwrap();
        assert_eq!(name(&nav), "b");
        nav.apply(Command::SwitchPane);
        nav.apply(Command::ToggleTag);
        nav.go_to(Arc::new(LocalFs), &t.path().join("a/b")).unwrap();
        let other = tempfile::tempdir().unwrap();
        nav.go_to(Arc::new(LocalFs), other.path()).unwrap();
        assert_eq!(nav.root_path(), std::path::absolute(other.path()).unwrap());
        assert_eq!(nav.tags.len(), 1, "tags survive re-rooting");
        assert!(
            nav.go_to(Arc::new(LocalFs), &t.path().join("nope"))
                .is_err()
        );
    }

    #[test]
    fn tagging_in_tree_pane_toggles_whole_directory() {
        let t = fixture();
        let mut nav = Navigator::new(open(&t));
        nav.apply(Command::CursorDown); // a
        nav.apply(Command::ToggleTag);
        assert_eq!(nav.tags.len(), 1);
        nav.apply(Command::ToggleTag);
        assert!(nav.tags.is_empty());
    }

    #[test]
    fn panel_listing_is_up_then_dirs_then_files() {
        let t = fixture();
        let mut nav = Navigator::new(open(&t));
        nav.set_panel(true);
        let names: Vec<_> = nav.files().iter().map(|e| e.name.clone()).collect();
        // The fixture root has a parent (the temp dir's parent), so `..` leads.
        assert_eq!(names, ["..", "a", "c", "top.md"]);
        nav.set_filter("*.md");
        let names: Vec<_> = nav.files().iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, ["..", "a", "c", "top.md"], "folders stay unfiltered");
        nav.set_filter("*.rs");
        let names: Vec<_> = nav.files().iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, ["..", "a", "c"]);
    }
}

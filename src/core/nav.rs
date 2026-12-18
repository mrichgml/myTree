//! Navigation state and command dispatch for the tree and file list. The UI
//! (phase 2) renders from this and forwards commands to [`Navigator::apply`].

use std::path::Path;

use super::filespec::Filespec;
use super::tags::TagSet;
use super::tree::{NodeId, Tree};
use crate::command::Command;
use crate::vfs::Entry;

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
    cursor: NodeId,
    file_cursor: usize,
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
            cursor: root,
            file_cursor: 0,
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

    /// Files of the current directory after the filter.
    pub fn files(&self) -> Vec<&Entry> {
        self.tree
            .files(self.cursor)
            .filter(|e| self.filter.matches(&e.name))
            .collect()
    }

    pub fn current_file(&self) -> Option<&Entry> {
        self.files().get(self.file_cursor).copied()
    }

    pub fn apply(&mut self, cmd: Command) -> Outcome {
        use Command::*;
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
                        self.tags.invert(&files);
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

    /// Set the filter for the file list (empty string shows everything).
    pub fn set_filter(&mut self, spec: &str) {
        self.filter = Filespec::parse(spec);
        self.clamp_file_cursor();
    }

    /// Tag files in the current directory matching a filespec.
    pub fn tag_by_spec(&mut self, spec: &str) -> usize {
        let files: Vec<Entry> = self.files().into_iter().cloned().collect();
        self.tags.tag_matching(&files, &Filespec::parse(spec))
    }

    fn select_dir(&mut self, id: NodeId) {
        if id != self.cursor {
            self.cursor = id;
            self.file_cursor = 0;
        }
        // Load the level so the file list has something to show.
        self.tree.load(id);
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
}

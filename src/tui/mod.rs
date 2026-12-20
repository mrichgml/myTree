//! The interactive screen: app state, input handling and rendering.

pub mod find;
pub mod format;
mod ops;
pub mod preview;
mod view;

use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::{Position, Rect};

use crate::command::Command;
use crate::core::nav::{Focus, Navigator, Outcome};
use crate::core::tree::Tree;
use crate::keymap::Keymap;
use crate::vfs::Vfs;

pub use view::draw;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Continue,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptKind {
    Filter,
    TagBySpec,
    GoToPath,
    CopyTo(Vec<PathBuf>),
    MoveTo(Vec<PathBuf>),
    Rename(PathBuf),
    MakeDir,
}

impl PromptKind {
    pub fn label(&self) -> String {
        let items = |v: &Vec<PathBuf>| match v.as_slice() {
            [one] => one
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            many => format!("{} items", many.len()),
        };
        match self {
            PromptKind::Filter => "Filter".into(),
            PromptKind::TagBySpec => "Tag files matching".into(),
            PromptKind::GoToPath => "Go to".into(),
            PromptKind::CopyTo(v) => format!("Copy {} to", items(v)),
            PromptKind::MoveTo(v) => format!("Move {} to", items(v)),
            PromptKind::Rename(_) => "Rename to".into(),
            PromptKind::MakeDir => "New folder".into(),
        }
    }
}

/// A one-line text editor shown in the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub kind: PromptKind,
    pub input: String,
    /// Cursor position as a char index into `input`.
    pub cursor: usize,
}

impl Prompt {
    fn new(kind: PromptKind, initial: &str) -> Self {
        Self {
            kind,
            input: initial.to_string(),
            cursor: initial.chars().count(),
        }
    }

    fn byte_at(&self, char_idx: usize) -> usize {
        self.input
            .char_indices()
            .nth(char_idx)
            .map_or(self.input.len(), |(i, _)| i)
    }

    /// Edit the line; returns false for keys the editor doesn't use.
    fn edit(&mut self, key: KeyEvent) -> bool {
        let len = self.input.chars().count();
        match key.code {
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                let at = self.byte_at(self.cursor);
                self.input.insert(at, c);
                self.cursor += 1;
            }
            KeyCode::Char('u') => {
                // Ctrl+U clears the line, as in shells.
                self.input.clear();
                self.cursor = 0;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                let at = self.byte_at(self.cursor);
                self.input.remove(at);
            }
            KeyCode::Delete if self.cursor < len => {
                let at = self.byte_at(self.cursor);
                self.input.remove(at);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(len),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = len,
            KeyCode::Backspace | KeyCode::Delete => {}
            _ => return false,
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Prompt(Prompt),
    Help {
        scroll: usize,
    },
    /// A yes/no question, such as confirming a delete.
    Confirm(ops::Confirm),
    /// A running job found an existing destination and is waiting.
    Conflict {
        path: PathBuf,
    },
    Find(find::Find),
    Preview(preview::Preview),
}

pub struct App {
    pub nav: Navigator,
    pub keymap: Keymap,
    pub mode: Mode,
    /// One-line message for the status bar; `true` marks an error.
    pub message: Option<(String, bool)>,
    /// The text of the active filter, for display and re-editing.
    pub filter_text: String,
    /// Width of the tree pane as a percentage of the screen.
    pub split: u16,
    vfs: Arc<dyn Vfs>,
    /// The background job in progress, if any.
    pub job: Option<ops::RunningJob>,
    pub theme: crate::theme::Theme,
    /// Two side-by-side file panels. `nav` is always the active one.
    pub dual: bool,
    /// The inactive panel. Swapped with `nav` by [`App::swap_panels`].
    pub other: Navigator,
    /// True when the left panel is the active one.
    pub left_active: bool,
    other_filter: String,
    other_offset: usize,
    /// Rows available to overlays (preview), from the last frame.
    pub(crate) body_height: usize,
    // Layout from the last frame, kept for scrolling and mouse hit-testing.
    pub(crate) tree_offset: usize,
    pub(crate) file_offset: usize,
    pub(crate) tree_area: Rect,
    pub(crate) file_area: Rect,
}

impl App {
    pub fn new(vfs: Arc<dyn Vfs>, start: &Path) -> io::Result<Self> {
        let start = crate::core::tree::normalize(&std::path::absolute(start)?);
        let tree = Tree::open(vfs.clone(), &start)?;
        let other_tree = Tree::open(vfs.clone(), &start)?;
        let mut nav = Navigator::new(tree);
        let mut other = Navigator::new(other_tree);
        nav.set_panel(true);
        other.set_panel(true);
        Ok(Self {
            nav,
            keymap: Keymap::default(),
            mode: Mode::Normal,
            message: None,
            filter_text: String::new(),
            split: 40,
            vfs,
            job: None,
            theme: crate::theme::Theme::default(),
            dual: true,
            other,
            left_active: true,
            other_filter: String::new(),
            other_offset: 0,
            body_height: 20,
            tree_offset: 0,
            file_offset: 0,
            tree_area: Rect::default(),
            file_area: Rect::default(),
        })
    }

    /// Make the other panel active. The rest of the app always talks to `nav`.
    pub fn swap_panels(&mut self) {
        mem::swap(&mut self.nav, &mut self.other);
        mem::swap(&mut self.filter_text, &mut self.other_filter);
        mem::swap(&mut self.file_offset, &mut self.other_offset);
        self.left_active = !self.left_active;
    }

    pub fn handle_event(&mut self, ev: &Event) -> Control {
        match ev {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.handle_key(*key),
            Event::Mouse(m) => {
                self.handle_mouse(m.kind, Position::new(m.column, m.row));
                Control::Continue
            }
            Event::Paste(text) => {
                match &mut self.mode {
                    Mode::Prompt(p) => {
                        for c in text.chars().filter(|c| !c.is_control()) {
                            p.edit(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
                        }
                    }
                    Mode::Find(f) => {
                        f.query.extend(text.chars().filter(|c| !c.is_control()));
                        f.update();
                    }
                    _ => {}
                }
                Control::Continue
            }
            _ => Control::Continue,
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> Control {
        match &mut self.mode {
            Mode::Prompt(p) => {
                match key.code {
                    KeyCode::Esc => self.mode = Mode::Normal,
                    KeyCode::Enter => {
                        let p = p.clone();
                        self.mode = Mode::Normal;
                        self.submit(p);
                    }
                    _ => {
                        p.edit(key);
                    }
                }
                Control::Continue
            }
            Mode::Help { scroll } => {
                let max = Command::ALL.len().saturating_sub(1);
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => *scroll = (*scroll + 1).min(max),
                    KeyCode::PageUp => *scroll = scroll.saturating_sub(10),
                    KeyCode::PageDown => *scroll = (*scroll + 10).min(max),
                    _ => self.mode = Mode::Normal,
                }
                Control::Continue
            }
            Mode::Confirm(_) => {
                self.confirm_key(key);
                Control::Continue
            }
            Mode::Conflict { .. } => {
                self.conflict_key(key);
                Control::Continue
            }
            Mode::Find(_) => {
                self.find_key(key);
                Control::Continue
            }
            Mode::Preview(p) => {
                let page = self.body_height.saturating_sub(2).max(1);
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => p.scroll_by(-1, page),
                    KeyCode::Down | KeyCode::Char('j') => p.scroll_by(1, page),
                    KeyCode::PageUp => p.scroll_by(-(page as isize), page),
                    KeyCode::PageDown | KeyCode::Char(' ') => p.scroll_by(page as isize, page),
                    KeyCode::Home | KeyCode::Char('g') => p.scroll_by(isize::MIN / 2, page),
                    KeyCode::End | KeyCode::Char('G') => p.scroll_by(isize::MAX / 2, page),
                    _ => self.mode = Mode::Normal,
                }
                Control::Continue
            }
            Mode::Normal => {
                self.message = None;
                if key.code == KeyCode::Esc {
                    if self.job.is_some() {
                        self.cancel_job();
                        return Control::Continue;
                    }
                    self.escape();
                    return Control::Continue;
                }
                match self.keymap.lookup(&key) {
                    Some(cmd) => self.run(cmd),
                    None => Control::Continue,
                }
            }
        }
    }

    /// Run a command in normal mode.
    pub fn run(&mut self, cmd: Command) -> Control {
        match cmd {
            Command::Help => self.mode = Mode::Help { scroll: 0 },
            Command::FuzzyFind => self.mode = Mode::Find(find::Find::new(&self.nav.tree)),
            Command::Preview => match (self.nav.focus, self.nav.current_file()) {
                (Focus::Files, Some(e)) if e.is_dir() => {
                    self.message = Some(("Select a file to view it".into(), false));
                }
                (Focus::Files, Some(e)) => {
                    self.mode = Mode::Preview(preview::Preview::load(&e.path))
                }
                _ => {
                    self.message =
                        Some(("Select a file in the file list to preview it".into(), false))
                }
            },
            Command::SwitchPane if self.dual => self.swap_panels(),
            Command::TogglePanels => {
                self.dual = !self.dual;
                self.nav.set_panel(self.dual);
                self.other.set_panel(self.dual);
                self.message = Some((
                    if self.dual { "Two panels" } else { "Tree view" }.into(),
                    false,
                ));
            }
            Command::Filter => {
                self.mode = Mode::Prompt(Prompt::new(PromptKind::Filter, &self.filter_text))
            }
            Command::TagBySpec => {
                self.mode = Mode::Prompt(Prompt::new(PromptKind::TagBySpec, "*."))
            }
            Command::GoToPath => {
                let here = self.nav.current_dir().display().to_string();
                self.mode = Mode::Prompt(Prompt::new(PromptKind::GoToPath, &here));
            }
            Command::SplitNarrower => self.split = self.split.saturating_sub(5).max(15),
            Command::SplitWider => self.split = (self.split + 5).min(85),
            Command::Copy
            | Command::Move
            | Command::Rename
            | Command::Delete
            | Command::MakeDir
            | Command::CopyTagged
            | Command::MoveTagged
            | Command::DeleteTagged
            | Command::Open => self.start_op(cmd),
            Command::Quit if self.job.is_some() => {
                self.message = Some((
                    "A job is still running. Press Esc to cancel it first.".into(),
                    true,
                ));
            }
            other => match self.nav.apply(other) {
                Outcome::Quit => return Control::Quit,
                Outcome::Handled => self.after_nav(other),
                Outcome::Unhandled(Command::Open) => self.start_op(Command::Open),
                // e.g. expand/collapse while the file list has focus.
                Outcome::Unhandled(_) => {}
            },
        }
        Control::Continue
    }

    /// Apply settings from the config file; warnings go to the status bar.
    pub fn apply_config(&mut self, loaded: crate::config::Loaded) {
        let g = &loaded.config.general;
        self.keymap = loaded.keymap;
        self.theme = loaded.theme;
        self.split = g.split.clamp(15, 85);
        for nav in [&mut self.nav, &mut self.other] {
            nav.tree.show_hidden = g.show_hidden;
            nav.tree.sort.key = loaded.sort;
            nav.tree.sort.descending = matches!(
                loaded.sort,
                crate::core::sort::SortKey::Size | crate::core::sort::SortKey::Modified
            );
            nav.tree.resort();
        }
        self.dual = loaded.panels;
        self.nav.set_panel(self.dual);
        self.other.set_panel(self.dual);
        if !loaded.warnings.is_empty() {
            let more = loaded.warnings.len() - 1;
            let extra = if more > 0 {
                format!(" (+{more} more)")
            } else {
                String::new()
            };
            self.message = Some((format!("Config: {}{extra}", loaded.warnings[0]), true));
        }
    }

    fn find_key(&mut self, key: KeyEvent) {
        let Mode::Find(f) = &mut self.mode else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Enter => {
                let hit = f.selected_hit().cloned();
                self.mode = Mode::Normal;
                if let Some(hit) = hit {
                    self.jump_to(&hit.path, hit.is_dir);
                }
            }
            KeyCode::Up => f.move_selection(-1),
            KeyCode::Down => f.move_selection(1),
            KeyCode::Char('p') if ctrl => f.move_selection(-1),
            KeyCode::Char('n') if ctrl => f.move_selection(1),
            KeyCode::PageUp => f.move_selection(-10),
            KeyCode::PageDown => f.move_selection(10),
            KeyCode::Char('u') if ctrl => {
                f.query.clear();
                f.update();
            }
            KeyCode::Backspace => {
                f.query.pop();
                f.update();
            }
            KeyCode::Char(c) if !ctrl => {
                f.query.push(c);
                f.update();
            }
            _ => {}
        }
    }

    /// Put the cursor on a directory, or on a file in its directory's list.
    fn jump_to(&mut self, path: &Path, is_dir: bool) {
        if is_dir {
            self.nav.select_path(path);
            if !self.dual {
                self.nav.focus = Focus::Tree;
            }
            return;
        }
        let Some(parent) = path.parent() else { return };
        self.nav.select_path(parent);
        self.nav.focus = Focus::Files;
        self.nav.select_file(path);
        if self.nav.current_file().map(|e| e.path.as_path()) != Some(path) {
            // A filter or branch view hid it; show the plain folder instead.
            self.filter_text.clear();
            self.nav.set_filter("");
            if self.nav.branch_view {
                self.nav.apply(Command::BranchView);
            }
            self.nav.focus = Focus::Files;
            self.nav.select_file(path);
        }
    }

    fn after_nav(&mut self, cmd: Command) {
        let msg = match cmd {
            Command::BranchView if self.nav.branch_view => {
                Some("Branch view: all files below this directory".into())
            }
            Command::CycleSort => Some(format!("Sorted by {}", view::sort_label(&self.nav))),
            Command::LogBranch => {
                let s = self.nav.tree.stats(self.nav.cursor());
                Some(format!("Logged {} directories, {} files", s.dirs, s.files))
            }
            Command::ToggleHidden => Some(
                if self.nav.tree.show_hidden {
                    "Showing hidden files"
                } else {
                    "Hiding hidden files"
                }
                .into(),
            ),
            _ => None,
        };
        if let Some(m) = msg {
            self.message = Some((m, false));
        }
    }

    /// Esc backs out of branch view, then clears the filter.
    fn escape(&mut self) {
        if self.nav.branch_view {
            self.nav.apply(Command::BranchView);
        } else if !self.filter_text.is_empty() {
            self.filter_text.clear();
            self.nav.set_filter("");
        }
    }

    fn submit(&mut self, p: Prompt) {
        let text = p.input.trim();
        match p.kind {
            PromptKind::Filter => {
                self.filter_text = text.to_string();
                self.nav.set_filter(text);
            }
            PromptKind::TagBySpec => {
                let n = self.nav.tag_by_spec(text);
                self.message = Some((format!("Tagged {n} files matching {text}"), false));
            }
            PromptKind::GoToPath => {
                let path = expand_home(text);
                if let Err(e) = self.nav.go_to(self.vfs.clone(), &path) {
                    self.message = Some((format!("Can't open {}: {e}", path.display()), true));
                }
            }
            other => self.submit_op(other, text),
        }
    }

    fn handle_mouse(&mut self, kind: MouseEventKind, at: Position) {
        if self.mode != Mode::Normal {
            return;
        }
        if self.dual {
            self.handle_mouse_dual(kind, at);
            return;
        }
        let in_tree = self.tree_area.contains(at);
        let in_files = self.file_area.contains(at);
        match kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if in_tree || in_files => {
                self.nav.focus = if in_tree { Focus::Tree } else { Focus::Files };
                let cmd = if kind == MouseEventKind::ScrollUp {
                    Command::CursorUp
                } else {
                    Command::CursorDown
                };
                for _ in 0..3 {
                    self.nav.apply(cmd);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // Rows start one line below the pane's top border.
                if in_tree && at.y > self.tree_area.y {
                    self.nav.select_tree_row(
                        self.tree_offset + usize::from(at.y - self.tree_area.y - 1),
                    );
                } else if in_files && at.y > self.file_area.y {
                    self.nav.select_file_row(
                        self.file_offset + usize::from(at.y - self.file_area.y - 1),
                    );
                }
            }
            _ => {}
        }
    }

    /// In dual mode the left panel is `tree_area` and the right is `file_area`.
    /// Acting on the inactive panel swaps first so `nav` stays the active one.
    fn handle_mouse_dual(&mut self, kind: MouseEventKind, at: Position) {
        let in_left = self.tree_area.contains(at);
        let in_right = self.file_area.contains(at);
        if !in_left && !in_right {
            return;
        }
        let on_left = in_left;
        let inactive = on_left != self.left_active;
        match kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if inactive {
                    self.swap_panels();
                }
                self.nav.focus = Focus::Files;
                let cmd = if kind == MouseEventKind::ScrollUp {
                    Command::CursorUp
                } else {
                    Command::CursorDown
                };
                for _ in 0..3 {
                    self.nav.apply(cmd);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let area = if on_left {
                    self.tree_area
                } else {
                    self.file_area
                };
                if at.y > area.y {
                    if inactive {
                        self.swap_panels();
                    }
                    self.nav
                        .select_file_row(self.file_offset + usize::from(at.y - area.y - 1));
                }
            }
            _ => {}
        }
    }
}

/// Expand a leading `~` to the home directory.
fn expand_home(s: &str) -> PathBuf {
    if let Some(rest) = s.strip_prefix('~')
        && (rest.is_empty() || rest.starts_with(['/', '\\']))
        && let Some(home) = std::env::home_dir()
    {
        return home.join(rest.trim_start_matches(['/', '\\']));
    }
    PathBuf::from(s)
}

#[cfg(test)]
mod tests;

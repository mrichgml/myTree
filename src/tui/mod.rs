//! The interactive screen: app state, input handling and rendering.

pub mod format;
mod ops;
mod view;

use std::io;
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
        Ok(Self {
            nav: Navigator::new(tree),
            keymap: Keymap::default(),
            mode: Mode::Normal,
            message: None,
            filter_text: String::new(),
            split: 40,
            vfs,
            job: None,
            tree_offset: 0,
            file_offset: 0,
            tree_area: Rect::default(),
            file_area: Rect::default(),
        })
    }

    pub fn handle_event(&mut self, ev: &Event) -> Control {
        match ev {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.handle_key(*key),
            Event::Mouse(m) => {
                self.handle_mouse(m.kind, Position::new(m.column, m.row));
                Control::Continue
            }
            Event::Paste(text) => {
                if let Mode::Prompt(p) = &mut self.mode {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        p.edit(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
                    }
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
                Outcome::Unhandled(c) => {
                    self.message = Some((
                        format!(
                            "{} is not available yet (coming in a later phase)",
                            c.help()
                        ),
                        false,
                    ))
                }
            },
        }
        Control::Continue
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

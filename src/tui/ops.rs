//! File operations from the screen: choosing targets, prompts, confirmation,
//! conflict answers and following a background job's progress.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, TryRecvError};

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use super::{App, Mode, Prompt, PromptKind, expand_home};
use crate::command::Command;
use crate::core::nav::Focus;
use crate::ops::{
    self, ConflictChoice, DeleteMode, Job, JobEvent, JobKind, JobSpec, Progress, Summary,
};

/// What the OS calls its trash, for messages.
pub const TRASH_NAME: &str = if cfg!(windows) {
    "Recycle Bin"
} else {
    "Trash"
};

pub struct RunningJob {
    pub job: Job,
    pub progress: Progress,
    pending: Option<Sender<ConflictChoice>>,
}

impl RunningJob {
    pub fn kind(&self) -> JobKind {
        self.job.spec.kind
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm {
    pub question: String,
    action: ConfirmAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ConfirmAction {
    Trash(Vec<PathBuf>),
}

fn files(n: u64) -> String {
    if n == 1 {
        "1 file".into()
    } else {
        format!("{n} files")
    }
}

fn describe(paths: &[PathBuf]) -> String {
    match paths {
        [one] => one.file_name().map_or_else(
            || one.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        many => format!("{} items", many.len()),
    }
}

impl App {
    /// The paths a command acts on: tagged files, or the item under the cursor.
    fn targets(&self, tagged: bool) -> Result<Vec<PathBuf>, String> {
        if tagged {
            let v: Vec<PathBuf> = self
                .nav
                .tags
                .sorted()
                .into_iter()
                .map(Path::to_path_buf)
                .collect();
            return if v.is_empty() {
                Err("No files are tagged. Tag some with Space first.".into())
            } else {
                Ok(v)
            };
        }
        match self.nav.focus {
            Focus::Files => {
                let Some(e) = self.nav.current_file() else {
                    return Err("No file selected".into());
                };
                if e.name == ".." {
                    return Err("Select a file or folder".into());
                }
                Ok(vec![e.path.clone()])
            }
            Focus::Tree => Ok(vec![self.nav.current_dir().to_path_buf()]),
        }
    }

    fn fail(&mut self, msg: impl Into<String>) {
        self.message = Some((msg.into(), true));
    }

    pub(super) fn start_op(&mut self, cmd: Command) {
        use Command::*;
        let is_job = matches!(
            cmd,
            Copy | Move | Delete | CopyTagged | MoveTagged | DeleteTagged
        );
        if is_job && self.job.is_some() {
            return self.fail("Another job is running. Wait for it or press Esc to cancel it.");
        }
        let tagged = matches!(cmd, CopyTagged | MoveTagged | DeleteTagged);
        let targets = match cmd {
            MakeDir => Vec::new(),
            _ => match self.targets(tagged) {
                Ok(t) => t,
                Err(e) => return self.fail(e),
            },
        };
        let root = self.nav.root_path();
        let touches_root = targets.contains(&root);
        let dest = if self.dual {
            self.other.current_dir().display().to_string()
        } else {
            self.nav.current_dir().display().to_string()
        };
        match cmd {
            Copy | CopyTagged => {
                self.mode = Mode::Prompt(Prompt::new(PromptKind::CopyTo(targets), &dest))
            }
            Move | MoveTagged | Delete | DeleteTagged | Rename if touches_root => {
                self.fail("That's the top folder of the tree. Go to its parent (g) to change it.")
            }
            Move | MoveTagged => {
                self.mode = Mode::Prompt(Prompt::new(PromptKind::MoveTo(targets), &dest))
            }
            Delete | DeleteTagged => {
                let question = format!("Move {} to the {TRASH_NAME}?", describe(&targets));
                self.mode = Mode::Confirm(Confirm {
                    question,
                    action: ConfirmAction::Trash(targets),
                });
            }
            Rename => {
                let path = targets.into_iter().next().expect("one target");
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.mode = Mode::Prompt(Prompt::new(PromptKind::Rename(path), &name));
            }
            MakeDir => self.mode = Mode::Prompt(Prompt::new(PromptKind::MakeDir, "")),
            Open => {
                let path = &targets[0];
                match ops::open_default(path) {
                    Ok(()) => {
                        self.message = Some((format!("Opened {}", describe(&targets)), false))
                    }
                    Err(e) => self.fail(format!("Can't open {}: {e}", path.display())),
                }
            }
            _ => {}
        }
    }

    pub(super) fn submit_op(&mut self, kind: PromptKind, text: &str) {
        match kind {
            PromptKind::CopyTo(sources) | PromptKind::MoveTo(sources) if text.is_empty() => {
                let _ = sources;
                self.fail("No destination given")
            }
            PromptKind::CopyTo(sources) => self.start_transfer(sources, text, false),
            PromptKind::MoveTo(sources) => self.start_transfer(sources, text, true),
            PromptKind::Rename(path) => match ops::rename(&path, text) {
                Ok(new) => {
                    if self.nav.tags.is_tagged(&path) {
                        self.nav.tags.untag(&path);
                        self.nav.tags.tag(&new);
                    }
                    self.nav.refresh_paths([path.as_path(), new.as_path()]);
                    self.other.refresh_paths([path.as_path(), new.as_path()]);
                    if self.nav.focus == Focus::Tree {
                        self.nav.select_path(&new);
                    } else {
                        self.nav.select_file(&new);
                    }
                    self.message = Some((format!("Renamed to {text}"), false));
                }
                Err(e) => self.fail(format!("Can't rename: {e}")),
            },
            PromptKind::MakeDir => {
                let parent = self.nav.current_dir().to_path_buf();
                match ops::make_dir(&parent, text) {
                    Ok(new) => {
                        self.nav.refresh_paths([parent.as_path()]);
                        self.other.refresh_paths([parent.as_path()]);
                        if self.nav.panel {
                            self.nav.select_file(&new);
                        } else {
                            self.nav.select_path(&new);
                        }
                        self.message = Some((format!("Created {}", new.display()), false));
                    }
                    Err(e) => self.fail(format!("Can't create folder: {e}")),
                }
            }
            _ => {}
        }
    }

    fn start_transfer(&mut self, sources: Vec<PathBuf>, text: &str, moving: bool) {
        let mut dest = expand_home(text);
        if dest.is_relative() {
            dest = self.nav.current_dir().join(dest);
        }
        // `..\b` must become a plain path so the tree can find (and refresh) it.
        let dest = crate::core::tree::normalize(&dest);
        if !dest.is_dir() {
            return self.fail(format!(
                "{} is not a folder. Create it first with n.",
                dest.display()
            ));
        }
        let spec = if moving {
            JobSpec::moving(sources, dest)
        } else {
            JobSpec::copy(sources, dest)
        };
        self.spawn_job(spec);
    }

    #[cfg(test)]
    pub(super) fn spawn_job_for_test(&mut self, spec: JobSpec) {
        self.spawn_job(spec);
    }

    fn spawn_job(&mut self, spec: JobSpec) {
        self.job = Some(RunningJob {
            job: Job::spawn(spec),
            progress: Progress::default(),
            pending: None,
        });
    }

    pub(super) fn confirm_key(&mut self, key: KeyEvent) {
        let Mode::Confirm(c) = std::mem::replace(&mut self.mode, Mode::Normal) else {
            return;
        };
        if !matches!(key.code, KeyCode::Char('y' | 'Y') | KeyCode::Enter) {
            self.message = Some(("Cancelled".into(), false));
            return;
        }
        match c.action {
            ConfirmAction::Trash(paths) => {
                if self.job.is_some() {
                    return self.fail("Another job is running.");
                }
                self.spawn_job(JobSpec::delete(paths, DeleteMode::Trash));
            }
        }
    }

    pub(super) fn conflict_key(&mut self, key: KeyEvent) {
        let choice = match key.code {
            KeyCode::Char('o') => ConflictChoice::Overwrite,
            KeyCode::Char('O') => ConflictChoice::OverwriteAll,
            KeyCode::Char('s') => ConflictChoice::Skip,
            KeyCode::Char('S') => ConflictChoice::SkipAll,
            KeyCode::Esc | KeyCode::Char('c') => ConflictChoice::Cancel,
            _ => return,
        };
        self.mode = Mode::Normal;
        if let Some(job) = &mut self.job
            && let Some(reply) = job.pending.take()
        {
            let _ = reply.send(choice);
        }
    }

    pub fn cancel_job(&mut self) {
        if let Some(job) = &mut self.job {
            job.job.cancel();
            if let Some(reply) = job.pending.take() {
                let _ = reply.send(ConflictChoice::Cancel);
            }
            self.message = Some(("Cancelling...".into(), false));
        }
    }

    /// Process messages from the background job. Returns true if anything changed.
    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        loop {
            let Some(job) = &mut self.job else {
                return changed;
            };
            let ev = match job.job.events.try_recv() {
                Ok(ev) => ev,
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    self.job = None;
                    return true;
                }
            };
            changed = true;
            match ev {
                JobEvent::Progress(p) => job.progress = p,
                JobEvent::Conflict { path, reply } => {
                    job.pending = Some(reply);
                    self.mode = Mode::Conflict { path };
                }
                JobEvent::Done(summary) => {
                    let spec = self.job.take().expect("job present").job.spec;
                    self.finish(spec, summary);
                }
            }
        }
    }

    fn finish(&mut self, spec: JobSpec, s: Summary) {
        if matches!(self.mode, Mode::Conflict { .. }) {
            self.mode = Mode::Normal;
        }
        for p in &s.completed {
            self.nav.tags.untag(p);
            self.other.tags.untag(p);
        }
        let mut touched: Vec<PathBuf> = spec.sources.clone();
        if let Some(d) = &spec.dest {
            touched.push(d.clone());
        }
        self.nav.refresh_paths(touched.iter().map(PathBuf::as_path));
        self.other
            .refresh_paths(touched.iter().map(PathBuf::as_path));

        let done = match spec.kind {
            JobKind::Copy => "Copied",
            JobKind::Move => "Moved",
            JobKind::Delete => "Moved to the {TRASH_NAME}",
        }
        .replace("{TRASH_NAME}", TRASH_NAME);
        let mut msg = if s.cancelled {
            format!("Cancelled after {}", files(s.files))
        } else if spec.kind == JobKind::Delete {
            format!("{done}: {}", describe(&s.completed))
        } else {
            format!(
                "{done} {} ({})",
                files(s.files),
                super::format::human_size(s.bytes)
            )
        };
        if s.skipped > 0 {
            msg.push_str(&format!(", {} skipped", s.skipped));
        }
        let error = !s.errors.is_empty();
        if let Some((path, e)) = s.errors.first() {
            msg.push_str(&format!(
                ". {} error(s), first: {}: {e}",
                s.errors.len(),
                path.display()
            ));
        }
        self.message = Some((msg, error));
    }
}

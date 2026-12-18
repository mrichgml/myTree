//! Background jobs: copy, move and delete with progress, cancellation and
//! conflict prompts.
//!
//! Copies are written to `<name>.mytree-part` and renamed into place only
//! when complete, so a cancelled or failed copy never leaves a truncated
//! file under the real name.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

const PART_SUFFIX: &str = ".mytree-part";
const CHUNK: usize = 1 << 20;
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Copy,
    Move,
    Delete,
}

impl JobKind {
    pub fn verb(self) -> &'static str {
        match self {
            JobKind::Copy => "Copying",
            JobKind::Move => "Moving",
            JobKind::Delete => "Deleting",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteMode {
    /// Send to the Recycle Bin / Trash.
    Trash,
    /// Remove for good.
    Permanent,
}

#[derive(Debug, Clone)]
pub struct JobSpec {
    pub kind: JobKind,
    pub sources: Vec<PathBuf>,
    /// Destination directory for copy and move.
    pub dest: Option<PathBuf>,
    pub delete_mode: DeleteMode,
    /// Pause after each copied chunk. Only for tests that need a slow copy.
    pub chunk_delay: Option<Duration>,
}

impl JobSpec {
    pub fn copy(sources: Vec<PathBuf>, dest: PathBuf) -> Self {
        Self {
            kind: JobKind::Copy,
            sources,
            dest: Some(dest),
            delete_mode: DeleteMode::Trash,
            chunk_delay: None,
        }
    }

    pub fn moving(sources: Vec<PathBuf>, dest: PathBuf) -> Self {
        Self {
            kind: JobKind::Move,
            ..Self::copy(sources, dest)
        }
    }

    pub fn delete(sources: Vec<PathBuf>, mode: DeleteMode) -> Self {
        Self {
            kind: JobKind::Delete,
            sources,
            dest: None,
            delete_mode: mode,
            chunk_delay: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Overwrite,
    Skip,
    OverwriteAll,
    SkipAll,
    Cancel,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: PathBuf,
}

impl Progress {
    /// Completion from 0.0 to 1.0, by bytes when there are any.
    pub fn fraction(&self) -> f64 {
        if self.bytes_total > 0 {
            self.bytes_done as f64 / self.bytes_total as f64
        } else if self.files_total > 0 {
            self.files_done as f64 / self.files_total as f64
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Summary {
    /// Top-level sources that were fully handled (and may be untagged).
    pub completed: Vec<PathBuf>,
    pub skipped: usize,
    pub errors: Vec<(PathBuf, String)>,
    pub cancelled: bool,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Debug)]
pub enum JobEvent {
    Progress(Progress),
    /// The destination exists. The job waits for an answer on `reply`.
    Conflict {
        path: PathBuf,
        reply: Sender<ConflictChoice>,
    },
    Done(Summary),
}

/// A running job. Dropping it does not stop the thread; call [`Job::cancel`].
pub struct Job {
    pub spec: JobSpec,
    pub events: Receiver<JobEvent>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn spawn(spec: JobSpec) -> Self {
        let (tx, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            spec: spec.clone(),
            tx,
            cancel: cancel.clone(),
            progress: Progress::default(),
            last_sent: Instant::now(),
            policy: None,
            approved: None,
            summary: Summary::default(),
        };
        thread::spawn(move || worker.run());
        Self {
            spec,
            events,
            cancel,
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Block until the job ends, answering conflicts with `answer`. For
    /// tests and headless use.
    pub fn wait(self, mut answer: impl FnMut(&Path) -> ConflictChoice) -> Summary {
        for ev in self.events.iter() {
            match ev {
                JobEvent::Conflict { path, reply } => {
                    let _ = reply.send(answer(&path));
                }
                JobEvent::Done(s) => return s,
                JobEvent::Progress(_) => {}
            }
        }
        Summary {
            cancelled: true,
            ..Summary::default()
        }
    }
}

/// Raised inside the worker to stop the whole job.
struct Cancelled;

enum Resolution {
    Write,
    Skip,
}

enum FastMove {
    Done,
    Skipped,
    Fallback,
}

struct Worker {
    spec: JobSpec,
    tx: Sender<JobEvent>,
    cancel: Arc<AtomicBool>,
    progress: Progress,
    last_sent: Instant,
    /// A sticky "all" answer to conflicts.
    policy: Option<ConflictChoice>,
    /// A destination the user already agreed to overwrite.
    approved: Option<PathBuf>,
    summary: Summary,
}

impl Worker {
    fn run(mut self) {
        let result = self.run_inner();
        self.summary.cancelled = result.is_err();
        self.summary.files = self.progress.files_done;
        self.summary.bytes = self.progress.bytes_done;
        let _ = self.tx.send(JobEvent::Done(self.summary));
    }

    fn run_inner(&mut self) -> Result<(), Cancelled> {
        self.measure()?;
        self.send_progress(true);
        let sources = self.spec.sources.clone();
        for src in sources {
            self.check_cancel()?;
            let ok = match self.spec.kind {
                JobKind::Delete => self.delete_one(&src),
                JobKind::Copy | JobKind::Move => {
                    let dest_dir = self
                        .spec
                        .dest
                        .clone()
                        .expect("copy and move need a destination");
                    self.transfer_top(&src, &dest_dir)?
                }
            };
            if ok {
                self.summary.completed.push(src);
            }
        }
        self.send_progress(true);
        Ok(())
    }

    fn check_cancel(&self) -> Result<(), Cancelled> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    fn send_progress(&mut self, force: bool) {
        if force || self.last_sent.elapsed() >= PROGRESS_EVERY {
            let _ = self.tx.send(JobEvent::Progress(self.progress.clone()));
            self.last_sent = Instant::now();
        }
    }

    fn error(&mut self, path: &Path, e: impl ToString) {
        self.summary
            .errors
            .push((path.to_path_buf(), e.to_string()));
    }

    /// Count files and bytes up front for a meaningful progress bar.
    fn measure(&mut self) -> Result<(), Cancelled> {
        let mut stack: Vec<PathBuf> = self.spec.sources.clone();
        while let Some(p) = stack.pop() {
            self.check_cancel()?;
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.is_dir() && self.spec.kind != JobKind::Delete {
                if let Ok(rd) = fs::read_dir(&p) {
                    stack.extend(rd.flatten().map(|e| e.path()));
                }
            } else {
                self.progress.files_total += 1;
                if meta.is_file() {
                    self.progress.bytes_total += meta.len();
                }
            }
        }
        if self.spec.kind == JobKind::Delete {
            // Trash takes whole items; progress counts items, not bytes.
            self.progress.bytes_total = 0;
        }
        Ok(())
    }

    fn delete_one(&mut self, src: &Path) -> bool {
        self.progress.current = src.to_path_buf();
        self.send_progress(false);
        let result = match self.spec.delete_mode {
            DeleteMode::Trash => trash::delete(src).map_err(|e| e.to_string()),
            DeleteMode::Permanent => {
                let r = match fs::symlink_metadata(src) {
                    Ok(m) if m.is_dir() => fs::remove_dir_all(src),
                    _ => fs::remove_file(src),
                };
                r.map_err(|e| e.to_string())
            }
        };
        self.progress.files_done += 1;
        match result {
            Ok(()) => true,
            Err(e) => {
                self.error(src, e);
                false
            }
        }
    }

    /// Ask what to do about an existing destination.
    fn resolve(&mut self, dest: &Path) -> Result<Resolution, Cancelled> {
        if self.approved.as_deref() == Some(dest) {
            return Ok(Resolution::Write);
        }
        let choice = match self.policy {
            Some(p) => p,
            None => {
                let (reply, answer) = mpsc::channel();
                if self
                    .tx
                    .send(JobEvent::Conflict {
                        path: dest.to_path_buf(),
                        reply,
                    })
                    .is_err()
                {
                    return Err(Cancelled);
                }
                // Wait for the user, but keep honouring cancellation.
                loop {
                    match answer.recv_timeout(Duration::from_millis(100)) {
                        Ok(c) => break c,
                        Err(mpsc::RecvTimeoutError::Timeout) => self.check_cancel()?,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Cancelled),
                    }
                }
            }
        };
        match choice {
            ConflictChoice::OverwriteAll | ConflictChoice::SkipAll => self.policy = Some(choice),
            _ => {}
        }
        match choice {
            ConflictChoice::Overwrite | ConflictChoice::OverwriteAll => Ok(Resolution::Write),
            ConflictChoice::Skip | ConflictChoice::SkipAll => Ok(Resolution::Skip),
            ConflictChoice::Cancel => Err(Cancelled),
        }
    }

    /// Copy or move one selected item into `dest_dir`. Returns whether it
    /// was handled completely (nothing skipped, no errors).
    fn transfer_top(&mut self, src: &Path, dest_dir: &Path) -> Result<bool, Cancelled> {
        let Some(name) = src.file_name() else {
            self.error(src, "cannot copy a drive or root folder");
            return Ok(false);
        };
        let dest = dest_dir.join(name);
        if dest_dir.starts_with(src) {
            self.error(src, "cannot copy or move a folder into itself");
            return Ok(false);
        }
        if dest == src {
            self.error(src, "source and destination are the same");
            return Ok(false);
        }
        let before = (self.summary.skipped, self.summary.errors.len());

        if self.spec.kind == JobKind::Move {
            match self.try_fast_move(src, &dest)? {
                FastMove::Done => return Ok(true),
                FastMove::Skipped => return Ok(false),
                FastMove::Fallback => {}
            }
        }
        self.copy_item(src, &dest)?;
        let clean = (self.summary.skipped, self.summary.errors.len()) == before;
        if self.spec.kind == JobKind::Move && clean {
            // Everything arrived; now remove the original.
            let r = if src.is_dir() && !src.is_symlink() {
                fs::remove_dir_all(src)
            } else {
                fs::remove_file(src)
            };
            if let Err(e) = r {
                self.error(
                    src,
                    format!("copied, but could not remove the original: {e}"),
                );
                return Ok(false);
            }
        }
        Ok(clean)
    }

    /// A rename is instant on the same drive. Falls back to copy + delete
    /// when the destination folder exists (merge) or is on another drive.
    fn try_fast_move(&mut self, src: &Path, dest: &Path) -> Result<FastMove, Cancelled> {
        if let Ok(dm) = fs::symlink_metadata(dest) {
            match self.resolve(dest)? {
                Resolution::Skip => {
                    self.summary.skipped += 1;
                    self.count_skipped(src);
                    return Ok(FastMove::Skipped);
                }
                Resolution::Write => {
                    // Don't ask about this destination again in the fallback.
                    self.approved = Some(dest.to_path_buf());
                    if dm.is_dir() {
                        return Ok(FastMove::Fallback);
                    }
                }
            }
        }
        match fs::rename(src, dest) {
            Ok(()) => {
                self.count_done(tree_size(dest));
                Ok(FastMove::Done)
            }
            Err(_) => Ok(FastMove::Fallback),
        }
    }

    fn count_done(&mut self, (files, bytes): (u64, u64)) {
        self.progress.files_done += files;
        self.progress.bytes_done += bytes;
        self.send_progress(false);
    }

    fn count_skipped(&mut self, src: &Path) {
        let (files, bytes) = tree_size(src);
        self.count_done((files, bytes));
    }

    /// Copy a file, folder or link to `dest`, recursing into folders.
    fn copy_item(&mut self, src: &Path, dest: &Path) -> Result<(), Cancelled> {
        self.check_cancel()?;
        let meta = match fs::symlink_metadata(src) {
            Ok(m) => m,
            Err(e) => {
                self.error(src, e);
                return Ok(());
            }
        };
        if meta.is_dir() {
            match fs::symlink_metadata(dest) {
                Ok(m) if m.is_dir() => {} // merge into it
                Ok(_) => {
                    if let Resolution::Skip = self.resolve(dest)? {
                        self.summary.skipped += 1;
                        self.count_skipped(src);
                        return Ok(());
                    }
                    if let Err(e) = fs::remove_file(dest).and_then(|_| fs::create_dir(dest)) {
                        self.error(dest, e);
                        return Ok(());
                    }
                }
                Err(_) => {
                    if let Err(e) = fs::create_dir(dest) {
                        self.error(dest, e);
                        return Ok(());
                    }
                }
            }
            let entries = match fs::read_dir(src) {
                Ok(rd) => rd,
                Err(e) => {
                    self.error(src, e);
                    return Ok(());
                }
            };
            let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            children.sort();
            for child in children {
                let name = child
                    .file_name()
                    .expect("read_dir entries have names")
                    .to_owned();
                self.copy_item(&child, &dest.join(name))?;
            }
            return Ok(());
        }

        // A file (or link) whose destination already exists.
        if fs::symlink_metadata(dest).is_ok() {
            if let Resolution::Skip = self.resolve(dest)? {
                self.summary.skipped += 1;
                self.count_skipped(src);
                return Ok(());
            }
            if dest.is_dir() {
                self.error(dest, "a folder with this name is in the way");
                return Ok(());
            }
        }

        if meta.file_type().is_symlink() {
            self.copy_link(src, dest);
            self.progress.files_done += 1;
            return Ok(());
        }

        self.progress.current = src.to_path_buf();
        self.send_progress(true);
        match self.copy_file(src, dest) {
            Ok(()) => self.progress.files_done += 1,
            Err(CopyError::Cancelled) => return Err(Cancelled),
            Err(CopyError::Io(e)) => self.error(src, e),
        }
        Ok(())
    }

    fn copy_link(&mut self, src: &Path, dest: &Path) {
        #[cfg(unix)]
        {
            let r = fs::read_link(src).and_then(|target| {
                let _ = fs::remove_file(dest);
                std::os::unix::fs::symlink(target, dest)
            });
            if let Err(e) = r {
                self.error(src, e);
            }
        }
        #[cfg(not(unix))]
        {
            // Creating links on Windows needs extra rights; copy the target.
            if let Err(e) = fs::copy(src, dest) {
                self.error(src, e);
            }
        }
    }

    fn copy_file(&mut self, src: &Path, dest: &Path) -> Result<(), CopyError> {
        let part = part_path(dest);
        let result = self.copy_bytes(src, &part);
        match result {
            Ok(()) => {
                // Keep the modification time; ignore failures (FAT, network shares).
                if let Ok(m) = fs::metadata(src)
                    && let Ok(t) = m.modified()
                    && let Ok(f) = File::options().write(true).open(&part)
                {
                    let _ = f.set_modified(t);
                }
                if let Ok(m) = fs::metadata(src) {
                    let _ = fs::set_permissions(&part, m.permissions());
                }
                if let Err(e) = fs::rename(&part, dest) {
                    let _ = fs::remove_file(&part);
                    return Err(CopyError::Io(e));
                }
                Ok(())
            }
            Err(e) => {
                let _ = fs::remove_file(&part);
                Err(e)
            }
        }
    }

    fn copy_bytes(&mut self, src: &Path, part: &Path) -> Result<(), CopyError> {
        let mut input = File::open(src)?;
        let mut output = File::create(part)?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(CopyError::Cancelled);
            }
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n])?;
            self.progress.bytes_done += n as u64;
            self.send_progress(false);
            if let Some(d) = self.spec.chunk_delay {
                thread::sleep(d);
            }
        }
        output.sync_all()?;
        Ok(())
    }
}

enum CopyError {
    Cancelled,
    Io(io::Error),
}

impl From<io::Error> for CopyError {
    fn from(e: io::Error) -> Self {
        CopyError::Io(e)
    }
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(PART_SUFFIX);
    dest.with_file_name(name)
}

/// Files and bytes under a path, for progress after a rename or a skip.
fn tree_size(path: &Path) -> (u64, u64) {
    let mut files = 0;
    let mut bytes = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        match fs::symlink_metadata(&p) {
            Ok(m) if m.is_dir() => {
                if let Ok(rd) = fs::read_dir(&p) {
                    stack.extend(rd.flatten().map(|e| e.path()));
                }
            }
            Ok(m) => {
                files += 1;
                if m.is_file() {
                    bytes += m.len();
                }
            }
            Err(_) => {}
        }
    }
    (files, bytes)
}

#[cfg(test)]
mod tests;

//! File operations. Long operations (copy, move, delete) run as background
//! jobs on their own thread and report back over a channel, so the screen
//! never freezes. Quick ones (rename, new folder, open) are plain functions.

mod job;
mod quick;

pub use job::{ConflictChoice, DeleteMode, Job, JobEvent, JobKind, JobSpec, Progress, Summary};
pub use quick::{make_dir, open_default, rename};

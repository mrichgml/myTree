use super::*;

fn tree(root: &Path) {
    fs::create_dir_all(root.join("src/sub")).unwrap();
    fs::write(root.join("src/a.txt"), b"alpha").unwrap();
    fs::write(root.join("src/sub/b.bin"), vec![7u8; 3 * CHUNK + 5]).unwrap();
    fs::write(root.join("top.md"), b"# hi").unwrap();
}

fn no_conflicts(p: &Path) -> ConflictChoice {
    panic!("unexpected conflict at {}", p.display())
}

fn leftovers(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(p) = stack.pop() {
        for e in fs::read_dir(&p).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.to_string_lossy().ends_with(PART_SUFFIX) {
                out.push(path);
            }
        }
    }
    out
}

#[test]
fn copies_files_and_folders_with_progress_totals() {
    let t = tempfile::tempdir().unwrap();
    tree(t.path());
    let dest = t.path().join("out");
    fs::create_dir(&dest).unwrap();
    let job = Job::spawn(JobSpec::copy(
        vec![t.path().join("src"), t.path().join("top.md")],
        dest.clone(),
    ));
    let mut last = Progress::default();
    let mut summary = None;
    for ev in job.events.iter() {
        match ev {
            JobEvent::Progress(p) => last = p,
            JobEvent::Done(s) => {
                summary = Some(s);
                break;
            }
            JobEvent::Conflict { .. } => panic!("no conflicts expected"),
        }
    }
    let s = summary.unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(s.completed.len(), 2);
    assert_eq!((last.files_total, last.files_done), (3, 3));
    assert_eq!(last.bytes_total, last.bytes_done);
    assert_eq!(fs::read(dest.join("src/a.txt")).unwrap(), b"alpha");
    assert_eq!(
        fs::read(dest.join("src/sub/b.bin")).unwrap().len(),
        3 * CHUNK + 5
    );
    assert!(t.path().join("src/a.txt").exists(), "copy keeps the source");
    let src_t = fs::metadata(t.path().join("top.md"))
        .unwrap()
        .modified()
        .unwrap();
    let dst_t = fs::metadata(dest.join("top.md"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(src_t, dst_t, "modification time preserved");
    assert!(leftovers(t.path()).is_empty());
}

#[test]
fn cancel_mid_copy_leaves_no_partial_files() {
    let t = tempfile::tempdir().unwrap();
    let big = t.path().join("big.bin");
    fs::write(&big, vec![1u8; 20 * CHUNK]).unwrap();
    let dest = t.path().join("out");
    fs::create_dir(&dest).unwrap();
    let mut spec = JobSpec::copy(vec![big], dest.clone());
    spec.chunk_delay = Some(Duration::from_millis(20));
    let job = Job::spawn(spec);
    let mut summary = None;
    for ev in job.events.iter() {
        match ev {
            JobEvent::Progress(p) if p.bytes_done > 0 => job.cancel(),
            JobEvent::Done(s) => {
                summary = Some(s);
                break;
            }
            _ => {}
        }
    }
    let s = summary.unwrap();
    assert!(s.cancelled);
    assert!(s.completed.is_empty());
    assert!(
        !dest.join("big.bin").exists(),
        "no truncated file under the real name"
    );
    assert!(leftovers(t.path()).is_empty(), "part file removed");
}

#[test]
fn conflicts_skip_overwrite_and_all() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("src");
    fs::create_dir(&src).unwrap();
    for n in ["1.txt", "2.txt", "3.txt"] {
        fs::write(src.join(n), b"new").unwrap();
    }
    let dest = t.path().join("dest");
    fs::create_dir(&dest).unwrap();
    for n in ["1.txt", "2.txt", "3.txt"] {
        fs::write(dest.join(n), b"old").unwrap();
    }
    let sources: Vec<PathBuf> = ["1.txt", "2.txt", "3.txt"]
        .iter()
        .map(|n| src.join(n))
        .collect();

    // Skip the first, then overwrite all the rest.
    let mut asked = 0;
    let s = Job::spawn(JobSpec::copy(sources.clone(), dest.clone())).wait(|_| {
        asked += 1;
        if asked == 1 {
            ConflictChoice::Skip
        } else {
            ConflictChoice::OverwriteAll
        }
    });
    assert_eq!(asked, 2, "OverwriteAll stops further questions");
    assert_eq!(s.skipped, 1);
    assert_eq!(s.completed.len(), 2);
    assert_eq!(fs::read(dest.join("1.txt")).unwrap(), b"old");
    assert_eq!(fs::read(dest.join("3.txt")).unwrap(), b"new");

    // Cancel at the first question.
    let s = Job::spawn(JobSpec::copy(sources, dest)).wait(|_| ConflictChoice::Cancel);
    assert!(s.cancelled);
}

#[test]
fn move_renames_and_refuses_into_itself() {
    let t = tempfile::tempdir().unwrap();
    tree(t.path());
    let dest = t.path().join("moved");
    fs::create_dir(&dest).unwrap();
    let s =
        Job::spawn(JobSpec::moving(vec![t.path().join("src")], dest.clone())).wait(no_conflicts);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert!(!t.path().join("src").exists());
    assert!(dest.join("src/sub/b.bin").exists());

    let s = Job::spawn(JobSpec::moving(vec![dest.clone()], dest.join("src"))).wait(no_conflicts);
    assert_eq!(s.errors.len(), 1);
    assert!(dest.exists());
}

#[test]
fn move_merges_into_existing_folder() {
    let t = tempfile::tempdir().unwrap();
    tree(t.path());
    let dest = t.path().join("d");
    fs::create_dir_all(dest.join("src")).unwrap();
    fs::write(dest.join("src/keep.txt"), b"k").unwrap();
    let s = Job::spawn(JobSpec::moving(vec![t.path().join("src")], dest.clone()))
        .wait(|_| ConflictChoice::Overwrite);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(s.completed.len(), 1);
    assert!(dest.join("src/keep.txt").exists() && dest.join("src/a.txt").exists());
    assert!(!t.path().join("src").exists());
}

#[test]
fn move_skipped_keeps_source() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("f.txt"), b"src").unwrap();
    let dest = t.path().join("d");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("f.txt"), b"dst").unwrap();
    let s = Job::spawn(JobSpec::moving(vec![t.path().join("f.txt")], dest.clone()))
        .wait(|_| ConflictChoice::Skip);
    assert_eq!((s.skipped, s.completed.len()), (1, 0));
    assert!(t.path().join("f.txt").exists());
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"dst");
}

#[test]
fn permanent_delete() {
    let t = tempfile::tempdir().unwrap();
    tree(t.path());
    let s = Job::spawn(JobSpec::delete(
        vec![t.path().join("src"), t.path().join("top.md")],
        DeleteMode::Permanent,
    ))
    .wait(no_conflicts);
    assert_eq!(s.completed.len(), 2);
    assert!(!t.path().join("src").exists() && !t.path().join("top.md").exists());
}

#[test]
fn missing_source_is_reported_not_fatal() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("ok.txt"), b"1").unwrap();
    let dest = t.path().join("d");
    fs::create_dir(&dest).unwrap();
    let s = Job::spawn(JobSpec::copy(
        vec![t.path().join("gone.txt"), t.path().join("ok.txt")],
        dest.clone(),
    ))
    .wait(no_conflicts);
    assert_eq!(s.errors.len(), 1);
    assert!(dest.join("ok.txt").exists());
}

/// Real trash, Linux only: other CI runners have no usable trash for temp dirs.
#[cfg(target_os = "linux")]
#[test]
fn trash_delete_removes_from_folder() {
    let t = tempfile::tempdir_in(std::env::current_dir().unwrap().join("target")).unwrap();
    let f = t.path().join("to-trash.txt");
    fs::write(&f, b"bye").unwrap();
    let s = Job::spawn(JobSpec::delete(vec![f.clone()], DeleteMode::Trash)).wait(no_conflicts);
    if s.errors.is_empty() {
        assert!(!f.exists());
    } else {
        // Some sandboxes have no writable trash; the error must be reported.
        assert!(f.exists());
    }
}

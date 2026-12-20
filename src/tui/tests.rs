//! Screen tests: drive the app with key events and check the rendered buffer.

use std::fs;
use std::sync::Arc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::*;
use crate::vfs::LocalFs;

fn fixture() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let p = t.path();
    fs::create_dir_all(p.join("alpha/inner")).unwrap();
    fs::create_dir_all(p.join("beta")).unwrap();
    fs::write(p.join("readme.md"), b"hello").unwrap();
    fs::write(p.join("notes.txt"), b"x").unwrap();
    fs::write(p.join("alpha/日本語.txt"), b"abc").unwrap();
    fs::write(p.join("alpha/inner/deep.rs"), b"fn main() {}").unwrap();
    t
}

fn app(t: &tempfile::TempDir) -> App {
    let mut a = App::new(Arc::new(LocalFs), t.path()).unwrap();
    // Existing screen tests cover the tree + file list view.
    tree_layout(&mut a);
    a
}

fn tree_layout(a: &mut App) {
    a.dual = false;
    a.nav.set_panel(false);
    a.other.set_panel(false);
}

fn panel_app(t: &tempfile::TempDir) -> App {
    App::new(Arc::new(LocalFs), t.path()).unwrap()
}

fn row_named(a: &App, name: &str) -> usize {
    a.nav
        .files()
        .iter()
        .position(|e| e.name == name)
        .unwrap_or_else(|| panic!("{name} not in the list"))
}

fn select_named(a: &mut App, name: &str) {
    a.nav.select_file_row(row_named(a, name));
}

fn key(app: &mut App, code: KeyCode) -> Control {
    app.handle_event(&Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}

fn chars(app: &mut App, s: &str) {
    for c in s.chars() {
        key(app, KeyCode::Char(c));
    }
}

fn render(app: &mut App, w: u16, h: u16) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    term.backend().buffer().clone()
}

/// The screen as text. A wide character fills two cells; the second is
/// skipped so text reads as it does on screen.
fn text(buf: &Buffer) -> String {
    use unicode_width::UnicodeWidthStr;
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut x = 0;
        while x < buf.area.width {
            let sym = buf[(x, y)].symbol();
            out.push_str(sym);
            x += sym.width().max(1) as u16;
        }
        out.push('\n');
    }
    out
}

#[test]
fn first_screen_shows_tree_files_and_hints() {
    let t = fixture();
    let mut a = app(&t);
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains(" myTree "), "{s}");
    assert!(s.contains("├─+ alpha"), "{s}");
    assert!(s.contains("└─+ beta"), "{s}");
    assert!(s.contains("Files (2)"), "{s}");
    assert!(s.contains("notes.txt") && s.contains("readme.md"), "{s}");
    assert!(s.contains("2 files, 6 bytes"), "{s}");
    assert!(s.contains("? help"), "{s}");
}

#[test]
fn navigate_expand_and_tag() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Down); // alpha
    key(&mut a, KeyCode::Right); // expand
    let s = text(&render(&mut a, 100, 20));
    assert!(
        s.contains("│ └─  inner") || s.contains("│ └─+ inner"),
        "{s}"
    );
    assert!(s.contains("日本語.txt"), "{s}");

    key(&mut a, KeyCode::Tab);
    key(&mut a, KeyCode::Char(' '));
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("■ 日本語.txt"), "{s}");
    assert!(s.contains("1 tagged"), "{s}");
}

#[test]
fn filter_prompt_and_escape() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('f'));
    assert!(matches!(a.mode, Mode::Prompt(_)));
    chars(&mut a, "*.md");
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("Filter: *.md"), "{s}");
    key(&mut a, KeyCode::Enter);
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("Files (1) · *.md"), "{s}");
    assert!(!s.contains("notes.txt"), "{s}");
    key(&mut a, KeyCode::Esc);
    assert!(a.filter_text.is_empty());
    assert_eq!(a.nav.files().len(), 2);
}

#[test]
fn prompt_editing() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('f'));
    chars(&mut a, "ab");
    key(&mut a, KeyCode::Left);
    chars(&mut a, "é");
    key(&mut a, KeyCode::Home);
    key(&mut a, KeyCode::Delete);
    let Mode::Prompt(p) = &a.mode else { panic!() };
    assert_eq!(p.input, "éb");
    key(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn branch_view_lists_relative_paths() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('b'));
    let s = text(&render(&mut a, 110, 20));
    assert!(s.contains("· branch"), "{s}");
    let deep = std::path::Path::new("alpha").join("inner").join("deep.rs");
    assert!(s.contains(&deep.display().to_string()), "{s}");
}

#[test]
fn go_to_and_bad_path_message() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('g'));
    key(&mut a, KeyCode::Char('u') /* plain u is text */);
    // Clear the pre-filled path and type a new one.
    a.handle_event(&Event::Key(KeyEvent::new(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
    )));
    a.handle_event(&Event::Paste(
        t.path().join("alpha").join("inner").display().to_string(),
    ));
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.nav.tree.node(a.nav.cursor()).entry.name, "inner");

    key(&mut a, KeyCode::Char('g'));
    a.handle_event(&Event::Key(KeyEvent::new(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
    )));
    chars(&mut a, "/no/such/place");
    key(&mut a, KeyCode::Enter);
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("Can't open"), "{s}");
}

#[test]
fn help_overlay_find_and_quit() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('?'));
    let s = text(&render(&mut a, 100, 30));
    assert!(s.contains(" Keys "), "{s}");
    assert!(s.contains("q, F10") && s.contains("Quit"), "{s}");
    for _ in 0..3 {
        key(&mut a, KeyCode::PageDown);
    }
    let s = text(&render(&mut a, 100, 30));
    assert!(
        s.contains("Ctrl+c") && s.contains("Copy tagged files"),
        "{s}"
    );
    key(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, Mode::Normal);

    key(&mut a, KeyCode::Char('/'));
    let s = text(&render(&mut a, 100, 20));
    assert!(!s.contains("not available yet"), "{s}");
    key(&mut a, KeyCode::Esc);
    assert_eq!(key(&mut a, KeyCode::Char('q')), Control::Quit);
}

#[test]
fn mouse_click_selects_rows() {
    let t = fixture();
    let mut a = app(&t);
    render(&mut a, 100, 20);
    let click = |a: &mut App, x: u16, y: u16| {
        a.handle_event(&Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }))
    };
    // Tree pane starts at row 1 (below the title); its first item is row 2.
    click(&mut a, 5, 4); // third visible row: beta
    assert_eq!(a.nav.tree.node(a.nav.cursor()).entry.name, "beta");
    click(&mut a, 5, 2);
    click(&mut a, 60, 3); // second file
    assert_eq!(a.nav.focus, Focus::Files);
    assert_eq!(a.nav.current_file().unwrap().name, "readme.md");
}

#[test]
fn split_resizes_and_tiny_screens_do_not_panic() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char(']'));
    assert_eq!(a.split, 45);
    for _ in 0..20 {
        key(&mut a, KeyCode::Char('['));
    }
    assert_eq!(a.split, 15);
    key(&mut a, KeyCode::Char('?'));
    for (w, h) in [(1, 1), (10, 4), (30, 6), (200, 60)] {
        render(&mut a, w, h);
    }
}

#[test]
fn scrolling_keeps_cursor_visible_in_large_dirs() {
    let t = tempfile::tempdir().unwrap();
    for i in 0..500 {
        fs::write(t.path().join(format!("f{i:04}.txt")), b"").unwrap();
    }
    let mut a = app(&t);
    key(&mut a, KeyCode::Tab);
    render(&mut a, 80, 24);
    key(&mut a, KeyCode::End);
    let s = text(&render(&mut a, 80, 24));
    assert!(s.contains("f0499.txt"), "{s}");
    // 19 file rows fit, so paging moves 18 and keeps a row of context.
    key(&mut a, KeyCode::PageUp);
    assert_eq!(a.nav.current_file().unwrap().name, "f0481.txt");
    key(&mut a, KeyCode::PageUp);
    let s = text(&render(&mut a, 80, 24));
    assert!(s.contains("f0463.txt") && !s.contains("f0499.txt"), "{s}");
}

/// Run background work until the job finishes (or a conflict needs an answer).
fn settle(a: &mut App) {
    let start = std::time::Instant::now();
    while a.job.is_some() && !matches!(a.mode, Mode::Conflict { .. }) {
        a.tick();
        assert!(start.elapsed().as_secs() < 10, "job did not finish");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn clear_and_type(a: &mut App, s: &str) {
    a.handle_event(&Event::Key(KeyEvent::new(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
    )));
    a.handle_event(&Event::Paste(s.to_string()));
}

#[test]
fn copy_file_through_prompt_then_conflict_dialog() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Tab); // files: notes.txt
    key(&mut a, KeyCode::Char('c'));
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("Copy notes.txt to:"), "{s}");
    clear_and_type(&mut a, "beta"); // relative to the current folder
    key(&mut a, KeyCode::Enter);
    settle(&mut a);
    assert!(t.path().join("beta/notes.txt").exists());
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("Copied 1 file ("), "{s}");

    // Again: the destination exists now, so the job asks.
    key(&mut a, KeyCode::Char('c'));
    clear_and_type(&mut a, "beta");
    key(&mut a, KeyCode::Enter);
    settle(&mut a);
    let s = text(&render(&mut a, 100, 20));
    assert!(
        s.contains("Already exists") && s.contains("overwrite all"),
        "{s}"
    );
    key(&mut a, KeyCode::Char('s'));
    settle(&mut a);
    assert!(a.job.is_none());
    assert!(a.message.as_ref().unwrap().0.contains("1 skipped"));
}

#[test]
fn copy_tagged_untags_and_refreshes_destination() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('c')); // tree focus: nothing tagged is fine for plain copy
    key(&mut a, KeyCode::Esc);
    a.handle_event(&Event::Key(KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
    )));
    assert!(a.message.as_ref().unwrap().1, "no tags is an error");

    key(&mut a, KeyCode::Char('a')); // tag both root files
    assert_eq!(a.nav.tags.len(), 2);
    a.handle_event(&Event::Key(KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
    )));
    clear_and_type(&mut a, &t.path().join("alpha").display().to_string());
    key(&mut a, KeyCode::Enter);
    settle(&mut a);
    assert!(a.nav.tags.is_empty());
    key(&mut a, KeyCode::Down); // alpha
    let names: Vec<_> = a.nav.files().iter().map(|e| e.name.clone()).collect();
    assert!(
        names.contains(&"readme.md".to_string()) && names.contains(&"notes.txt".to_string()),
        "{names:?}"
    );
}

#[test]
fn move_dir_from_tree_and_refuse_root() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('m'));
    assert!(a.message.as_ref().unwrap().0.contains("top folder"));
    key(&mut a, KeyCode::Down); // alpha
    key(&mut a, KeyCode::Char('m'));
    clear_and_type(&mut a, &t.path().join("beta").display().to_string());
    key(&mut a, KeyCode::Enter);
    settle(&mut a);
    assert!(t.path().join("beta/alpha/inner/deep.rs").exists());
    assert!(!t.path().join("alpha").exists());
    // The cursor left the moved folder and the tree no longer shows it.
    let s = text(&render(&mut a, 100, 20));
    assert!(!s.contains("+ alpha") && !s.contains("- alpha"), "{s}");
}

#[test]
fn rename_and_make_dir() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Tab);
    key(&mut a, KeyCode::Char(' ')); // tag notes.txt (cursor moves to readme)
    key(&mut a, KeyCode::Up);
    key(&mut a, KeyCode::Char('r'));
    clear_and_type(&mut a, "zz-notes.txt");
    key(&mut a, KeyCode::Enter);
    assert!(t.path().join("zz-notes.txt").exists());
    assert_eq!(a.nav.current_file().unwrap().name, "zz-notes.txt");
    assert!(
        a.nav.tags.is_tagged(&t.path().join("zz-notes.txt")),
        "tag follows rename"
    );

    key(&mut a, KeyCode::Char('r'));
    clear_and_type(&mut a, "readme.md");
    key(&mut a, KeyCode::Enter);
    assert!(
        a.message.as_ref().unwrap().1,
        "renaming onto an existing file fails"
    );

    key(&mut a, KeyCode::Char('n'));
    chars(&mut a, "new folder");
    key(&mut a, KeyCode::Enter);
    assert!(t.path().join("new folder").is_dir());
    assert_eq!(a.nav.tree.node(a.nav.cursor()).entry.name, "new folder");
}

#[test]
fn delete_asks_first_and_no_cancels() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Tab);
    key(&mut a, KeyCode::Char('d'));
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("Move notes.txt to the"), "{s}");
    key(&mut a, KeyCode::Char('n'));
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.job.is_none());
    assert!(t.path().join("notes.txt").exists());
}

#[test]
fn progress_bar_and_esc_cancels_job() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("big.bin"), vec![0u8; 8 << 20]).unwrap();
    fs::create_dir(t.path().join("out")).unwrap();
    let mut a = app(&t);
    let mut spec = crate::ops::JobSpec::copy(vec![t.path().join("big.bin")], t.path().join("out"));
    spec.chunk_delay = Some(std::time::Duration::from_millis(30));
    a.spawn_job_for_test(spec);
    while a.job.as_ref().unwrap().progress.bytes_done == 0 {
        a.tick();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("Copying") && s.contains("Esc cancel"), "{s}");
    assert_eq!(
        key(&mut a, KeyCode::Char('q')),
        Control::Continue,
        "no quitting mid-job"
    );
    key(&mut a, KeyCode::Esc);
    settle(&mut a);
    assert!(a.message.as_ref().unwrap().0.starts_with("Cancelled"));
    assert!(
        fs::read_dir(t.path().join("out")).unwrap().next().is_none(),
        "nothing left behind"
    );
}

#[test]
fn copy_to_dot_dot_path_refreshes_already_viewed_destination() {
    let t = fixture();
    let mut a = app(&t);
    // View beta first so its (empty) file list is cached.
    key(&mut a, KeyCode::Down);
    key(&mut a, KeyCode::Down);
    assert_eq!(a.nav.tree.node(a.nav.cursor()).entry.name, "beta");
    assert!(a.nav.files().is_empty());
    // Copy alpha's file to ..\beta, typed relative to alpha.
    key(&mut a, KeyCode::Up);
    key(&mut a, KeyCode::Tab);
    key(&mut a, KeyCode::Char('c'));
    let sep = std::path::MAIN_SEPARATOR;
    clear_and_type(&mut a, &format!("..{sep}beta"));
    key(&mut a, KeyCode::Enter);
    settle(&mut a);
    assert!(t.path().join("beta/日本語.txt").exists());
    key(&mut a, KeyCode::Tab);
    key(&mut a, KeyCode::Down);
    let names: Vec<_> = a.nav.files().iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, ["日本語.txt"], "destination list was refreshed");
}

#[test]
fn fuzzy_find_jumps_to_file() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('*')); // read everything so deep files are searchable
    key(&mut a, KeyCode::Char('/'));
    chars(&mut a, "deep");
    let s = text(&render(&mut a, 100, 24));
    assert!(s.contains(" Find ") && s.contains("deep.rs"), "{s}");
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.nav.focus, Focus::Files);
    assert_eq!(a.nav.current_file().unwrap().name, "deep.rs");
    assert_eq!(a.nav.tree.node(a.nav.cursor()).entry.name, "inner");

    // Directories jump in the tree; Esc closes without moving.
    key(&mut a, KeyCode::Char('/'));
    chars(&mut a, "beta");
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.nav.focus, Focus::Tree);
    assert_eq!(a.nav.tree.node(a.nav.cursor()).entry.name, "beta");
    key(&mut a, KeyCode::Char('/'));
    key(&mut a, KeyCode::Esc);
    assert_eq!(a.nav.tree.node(a.nav.cursor()).entry.name, "beta");
}

#[test]
fn preview_shows_text_and_closes() {
    let t = fixture();
    let mut a = app(&t);
    key(&mut a, KeyCode::Char('v'));
    assert!(a.message.as_ref().unwrap().0.contains("Select a file"));
    key(&mut a, KeyCode::Tab);
    key(&mut a, KeyCode::Down); // readme.md
    key(&mut a, KeyCode::Char('v'));
    let s = text(&render(&mut a, 80, 20));
    assert!(s.contains(" readme.md ") && s.contains("1 hello"), "{s}");
    key(&mut a, KeyCode::Down); // scrolling a one-line file stays put
    assert!(matches!(a.mode, Mode::Preview(_)));
    key(&mut a, KeyCode::Esc);
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn config_applies_theme_keys_and_settings() {
    let t = fixture();
    let mut a = app(&t);
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.toml");
    fs::write(
        &cfg,
        "[general]\nsplit = 60\nsort = \"size\"\n[keys]\n\"x\" = \"quit\"\n[colors]\naccent = \"#112233\"\n",
    )
    .unwrap();
    a.apply_config(crate::config::load(Some(&cfg)));
    assert_eq!(a.split, 60);
    assert_eq!(a.theme.accent, ratatui::style::Color::Rgb(0x11, 0x22, 0x33));
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("sort: size ↓"), "{s}");
    assert_eq!(key(&mut a, KeyCode::Char('x')), Control::Quit);

    fs::write(&cfg, "[keys]\n\"x\" = \"explode\"\n").unwrap();
    a.apply_config(crate::config::load(Some(&cfg)));
    let (msg, err) = a.message.clone().unwrap();
    assert!(err && msg.starts_with("Config:"), "{msg}");
}

#[test]
fn panels_render_both_folders() {
    let t = fixture();
    let mut a = panel_app(&t);
    assert!(a.dual);
    let s = text(&render(&mut a, 120, 20));
    assert!(s.contains("Tab panel"), "{s}");
    assert!(s.contains("alpha") && s.contains("beta"), "{s}");
    assert!(s.contains("notes.txt") && s.contains("readme.md"), "{s}");
    assert!(s.contains(".."), "{s}");
    assert!(s.contains("dir"), "{s}");
    // Both panels show the start folder path in their titles.
    let path = a.nav.current_dir().display().to_string();
    let tail = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
    assert!(s.matches(&tail).count() >= 2, "{s}");
}

#[test]
fn enter_into_alpha_and_backspace_returns() {
    let t = fixture();
    let mut a = panel_app(&t);
    select_named(&mut a, "alpha");
    key(&mut a, KeyCode::Enter);
    assert_eq!(
        a.nav.current_dir().file_name().unwrap().to_string_lossy(),
        "alpha"
    );
    let s = text(&render(&mut a, 120, 20));
    assert!(s.contains("日本語.txt"), "{s}");
    key(&mut a, KeyCode::Backspace);
    assert_eq!(
        a.nav.current_dir(),
        crate::core::tree::normalize(&std::path::absolute(t.path()).unwrap())
    );
    assert_eq!(a.nav.current_file().unwrap().name, "alpha");
}

#[test]
fn tab_switches_the_active_panel() {
    let t = fixture();
    let mut a = panel_app(&t);
    assert!(a.left_active);
    select_named(&mut a, "beta");
    key(&mut a, KeyCode::Tab);
    assert!(!a.left_active);
    // The newly active panel still sits at the start folder, cursor at the top.
    assert_eq!(a.nav.file_cursor(), 0);
    select_named(&mut a, "alpha");
    key(&mut a, KeyCode::Tab);
    assert!(a.left_active);
    assert_eq!(a.nav.current_file().unwrap().name, "beta");
}

#[test]
fn copy_prefills_the_other_panel_and_lands_there() {
    let t = fixture();
    let mut a = panel_app(&t);
    key(&mut a, KeyCode::Tab);
    select_named(&mut a, "alpha");
    key(&mut a, KeyCode::Enter);
    key(&mut a, KeyCode::Tab);
    select_named(&mut a, "notes.txt");
    key(&mut a, KeyCode::Char('c'));
    let Mode::Prompt(p) = &a.mode else { panic!() };
    let dest = t.path().join("alpha");
    assert!(
        p.input.contains("alpha")
            && (p.input == dest.display().to_string()
                || std::path::Path::new(&p.input).ends_with("alpha")),
        "{}",
        p.input
    );
    key(&mut a, KeyCode::Enter);
    settle(&mut a);
    assert!(t.path().join("alpha/notes.txt").exists());
    let names: Vec<_> = a.other.files().iter().map(|e| e.name.clone()).collect();
    assert!(names.contains(&"notes.txt".to_string()), "{names:?}");
}

#[test]
fn parent_row_cannot_be_tagged_or_copied() {
    let t = fixture();
    let mut a = panel_app(&t);
    assert_eq!(a.nav.current_file().unwrap().name, "..");
    key(&mut a, KeyCode::Char(' '));
    assert!(a.nav.tags.is_empty());
    key(&mut a, KeyCode::Char('c'));
    let (msg, err) = a.message.clone().unwrap();
    assert!(err && msg.contains("Select a file or folder"), "{msg}");
    assert!(matches!(a.mode, Mode::Normal));
}

#[test]
fn f9_switches_to_tree_view_and_back() {
    let t = fixture();
    let mut a = panel_app(&t);
    key(&mut a, KeyCode::F(9));
    assert!(!a.dual);
    assert!(!a.nav.panel);
    assert_eq!(a.message.as_ref().unwrap().0, "Tree view");
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("├─+ alpha") || s.contains("Files (2)"), "{s}");
    // Any further key clears the status message so the hints return.
    key(&mut a, KeyCode::Down);
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("F9 panels"), "{s}");
    key(&mut a, KeyCode::F(9));
    assert!(a.dual);
    assert!(a.nav.panel);
    assert_eq!(a.message.as_ref().unwrap().0, "Two panels");
    let s = text(&render(&mut a, 120, 20));
    assert!(s.contains("Two panels") || s.contains("alpha"), "{s}");
}

#[test]
fn backspace_at_tree_root_reroots_to_parent() {
    let t = fixture();
    // Start inside a visible folder: the OS temp dir itself is named `.tmp…`
    // and would be hidden after re-rooting with hidden files off.
    let start = t.path().join("beta");
    let mut a = App::new(Arc::new(LocalFs), &start).unwrap();
    let parent = crate::core::tree::normalize(&std::path::absolute(t.path()).unwrap());
    key(&mut a, KeyCode::Backspace);
    assert_eq!(a.nav.current_dir(), parent.as_path());
    assert_eq!(a.nav.root_path(), parent);
    assert_eq!(a.nav.current_file().unwrap().name, "beta");
}

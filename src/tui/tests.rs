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
    App::new(Arc::new(LocalFs), t.path()).unwrap()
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
fn help_overlay_and_unimplemented_command() {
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

    key(&mut a, KeyCode::Char('c'));
    let s = text(&render(&mut a, 100, 20));
    assert!(s.contains("not available yet"), "{s}");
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
    let mut a = App::new(Arc::new(LocalFs), t.path()).unwrap();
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

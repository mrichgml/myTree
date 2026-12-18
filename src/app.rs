//! Application state for the spike. Pure logic, no terminal I/O, so it can be
//! unit-tested without a real console.

use std::collections::VecDeque;

use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind,
};

/// How many recent events the log keeps.
pub const EVENT_LOG_LEN: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Continue,
    Quit,
}

#[derive(Debug)]
pub struct App {
    pub width: u16,
    pub height: u16,
    pub resize_count: u32,
    pub events: VecDeque<String>,
    /// Facts about the host terminal, shown in the info pane.
    pub info: Vec<(&'static str, String)>,
}

impl App {
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            resize_count: 0,
            events: VecDeque::with_capacity(EVENT_LOG_LEN),
            info: Vec::new(),
        }
    }

    /// Record what we can learn about the terminal from the environment.
    pub fn detect_environment(&mut self) {
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| "-".into());
        self.info = vec![
            (
                "OS",
                format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            ),
            ("TERM", var("TERM")),
            ("TERM_PROGRAM", var("TERM_PROGRAM")),
            ("COLORTERM", var("COLORTERM")),
            (
                "Windows Terminal",
                if std::env::var_os("WT_SESSION").is_some() {
                    "yes"
                } else {
                    "no"
                }
                .into(),
            ),
        ];
    }

    /// Update state from one terminal event and say whether to keep running.
    pub fn handle_event(&mut self, ev: &Event) -> Control {
        match ev {
            Event::Key(key) => return self.handle_key(*key),
            Event::Mouse(mouse) => self.handle_mouse(*mouse),
            Event::Resize(w, h) => {
                self.width = *w;
                self.height = *h;
                self.resize_count += 1;
                self.log(format!("resize {w}x{h}"));
            }
            Event::Paste(text) => {
                self.log(format!("paste {} chars", text.chars().count()));
            }
            Event::FocusGained => self.log("focus gained".into()),
            Event::FocusLost => self.log("focus lost".into()),
        }
        Control::Continue
    }

    fn handle_key(&mut self, key: KeyEvent) -> Control {
        // Windows reports both press and release; act on press (and repeat) only
        // so behaviour matches Unix terminals.
        if key.kind == KeyEventKind::Release {
            return Control::Continue;
        }
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        if key.code == KeyCode::Char('q') || key.code == KeyCode::Esc || ctrl_c {
            return Control::Quit;
        }
        self.log(format!("key {}", describe_key(key)));
        Control::Continue
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        let what = match mouse.kind {
            MouseEventKind::Down(b) => format!("{b:?} down"),
            MouseEventKind::Up(b) => format!("{b:?} up"),
            MouseEventKind::Drag(b) => format!("{b:?} drag"),
            MouseEventKind::ScrollUp => "scroll up".into(),
            MouseEventKind::ScrollDown => "scroll down".into(),
            MouseEventKind::ScrollLeft => "scroll left".into(),
            MouseEventKind::ScrollRight => "scroll right".into(),
            // Plain motion is noisy; don't log it.
            MouseEventKind::Moved => return,
        };
        self.log(format!("mouse {what} at {},{}", mouse.column, mouse.row));
    }

    fn log(&mut self, line: String) {
        if self.events.len() == EVENT_LOG_LEN {
            self.events.pop_front();
        }
        self.events.push_back(line);
    }
}

/// Human-readable key name with modifiers, e.g. "Ctrl+Shift+F5".
pub fn describe_key(key: KeyEvent) -> String {
    let mut parts = Vec::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        parts.push("Ctrl".to_string());
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        parts.push("Alt".to_string());
    }
    // Shift is implied by an uppercase character, so only show it for other keys.
    let is_char = matches!(key.code, KeyCode::Char(_));
    if key.modifiers.contains(KeyModifiers::SHIFT) && !is_char {
        parts.push("Shift".to_string());
    }
    let name = match key.code {
        KeyCode::Char(' ') => "Space".to_string(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::F(n) => format!("F{n}"),
        other => format!("{other:?}"),
    };
    parts.push(name);
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyEventState, MouseButton};

    fn key(code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> Event {
        Event::Key(KeyEvent {
            code,
            modifiers,
            kind,
            state: KeyEventState::NONE,
        })
    }

    fn press(code: KeyCode) -> Event {
        key(code, KeyModifiers::NONE, KeyEventKind::Press)
    }

    #[test]
    fn q_esc_and_ctrl_c_quit() {
        let mut app = App::new(80, 24);
        assert_eq!(app.handle_event(&press(KeyCode::Char('q'))), Control::Quit);
        assert_eq!(app.handle_event(&press(KeyCode::Esc)), Control::Quit);
        let ctrl_c = key(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
            KeyEventKind::Press,
        );
        assert_eq!(app.handle_event(&ctrl_c), Control::Quit);
    }

    #[test]
    fn key_release_is_ignored() {
        let mut app = App::new(80, 24);
        let release = key(
            KeyCode::Char('q'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        assert_eq!(app.handle_event(&release), Control::Continue);
        assert!(app.events.is_empty());
    }

    #[test]
    fn resize_updates_size_and_logs() {
        let mut app = App::new(80, 24);
        app.handle_event(&Event::Resize(120, 40));
        assert_eq!((app.width, app.height, app.resize_count), (120, 40, 1));
        assert_eq!(app.events.back().unwrap(), "resize 120x40");
    }

    #[test]
    fn log_is_bounded() {
        let mut app = App::new(80, 24);
        for _ in 0..EVENT_LOG_LEN + 5 {
            app.handle_event(&press(KeyCode::Char('x')));
        }
        assert_eq!(app.events.len(), EVENT_LOG_LEN);
    }

    #[test]
    fn mouse_click_logged_but_motion_is_not() {
        let mut app = App::new(80, 24);
        let mouse = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                column: 3,
                row: 7,
                modifiers: KeyModifiers::NONE,
            })
        };
        app.handle_event(&mouse(MouseEventKind::Moved));
        assert!(app.events.is_empty());
        app.handle_event(&mouse(MouseEventKind::Down(MouseButton::Left)));
        assert_eq!(app.events.back().unwrap(), "mouse Left down at 3,7");
    }

    #[test]
    fn describes_modifier_combinations() {
        let k = |code, m| KeyEvent::new(code, m);
        assert_eq!(
            describe_key(k(
                KeyCode::F(5),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            "Ctrl+Shift+F5"
        );
        assert_eq!(
            describe_key(k(KeyCode::Char('T'), KeyModifiers::SHIFT)),
            "T"
        );
        assert_eq!(
            describe_key(k(KeyCode::Char(' '), KeyModifiers::NONE)),
            "Space"
        );
        assert_eq!(
            describe_key(k(KeyCode::Down, KeyModifiers::ALT)),
            "Alt+Down"
        );
    }
}

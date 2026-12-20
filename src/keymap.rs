//! Key bindings: maps key chords to [`Command`]s. Defaults live here; user
//! overrides will come from the config file (phase 4) through [`Keymap::bind_str`].

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::command::Command;

/// A key plus modifiers, normalised so that equal presses compare equal on
/// every platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyChord {
    code: KeyCodeKey,
    mods: u8,
}

// KeyCode is not Ord; keep a small ordered mirror of what we bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum KeyCodeKey {
    Char(char),
    F(u8),
    Named(Named),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Named {
    Enter,
    Esc,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Insert,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

const NAMED: &[(&str, Named, KeyCode)] = &[
    ("Enter", Named::Enter, KeyCode::Enter),
    ("Esc", Named::Esc, KeyCode::Esc),
    ("Tab", Named::Tab, KeyCode::Tab),
    ("BackTab", Named::BackTab, KeyCode::BackTab),
    ("Backspace", Named::Backspace, KeyCode::Backspace),
    ("Delete", Named::Delete, KeyCode::Delete),
    ("Insert", Named::Insert, KeyCode::Insert),
    ("Up", Named::Up, KeyCode::Up),
    ("Down", Named::Down, KeyCode::Down),
    ("Left", Named::Left, KeyCode::Left),
    ("Right", Named::Right, KeyCode::Right),
    ("PageUp", Named::PageUp, KeyCode::PageUp),
    ("PageDown", Named::PageDown, KeyCode::PageDown),
    ("Home", Named::Home, KeyCode::Home),
    ("End", Named::End, KeyCode::End),
];

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;

impl KeyChord {
    /// Normalise a terminal key event. Returns `None` for releases and keys
    /// we never bind (media keys, lone modifiers).
    pub fn from_event(ev: &KeyEvent) -> Option<Self> {
        if ev.kind == KeyEventKind::Release {
            return None;
        }
        let code = match ev.code {
            KeyCode::Char(c) => KeyCodeKey::Char(c),
            KeyCode::F(n) => KeyCodeKey::F(n),
            other => KeyCodeKey::Named(NAMED.iter().find(|(_, _, k)| *k == other)?.1),
        };
        let mut mods = 0;
        if ev.modifiers.contains(KeyModifiers::CONTROL) {
            mods |= CTRL;
        }
        if ev.modifiers.contains(KeyModifiers::ALT) {
            mods |= ALT;
        }
        if ev.modifiers.contains(KeyModifiers::SHIFT) {
            mods |= SHIFT;
        }
        Some(Self::normalise(code, mods))
    }

    fn normalise(code: KeyCodeKey, mut mods: u8) -> Self {
        let code = match code {
            KeyCodeKey::Char(c) => {
                // Shift is already in the character ('T', '?'); terminals
                // disagree on whether they also report it, so drop it. With
                // Ctrl, terminals report the lowercase letter.
                mods &= !SHIFT;
                if mods & CTRL != 0 {
                    KeyCodeKey::Char(c.to_ascii_lowercase())
                } else {
                    KeyCodeKey::Char(c)
                }
            }
            KeyCodeKey::Named(Named::BackTab) => {
                mods &= !SHIFT;
                code
            }
            other => other,
        };
        Self { code, mods }
    }
}

impl FromStr for KeyChord {
    type Err = String;

    /// Parse "Ctrl+Shift+F5", "t", "T", "Space", "PageDown", "/", "+".
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || format!("invalid key {s:?}");
        let (mods_part, key) = match s.rsplit_once('+') {
            // "+" alone or "Ctrl++".
            Some((m, "")) => (m.strip_suffix('+').unwrap_or(m), "+"),
            Some((m, k)) => (m, k),
            None => ("", s),
        };
        let mut mods = 0;
        for m in mods_part.split('+').filter(|m| !m.is_empty()) {
            mods |= match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => CTRL,
                "alt" | "meta" => ALT,
                "shift" => SHIFT,
                _ => return Err(err()),
            };
        }
        let mut chars = key.chars();
        let code = match (chars.next(), chars.next()) {
            (Some(c), None) => KeyCodeKey::Char(c),
            _ if key.eq_ignore_ascii_case("space") => KeyCodeKey::Char(' '),
            _ if key.len() > 1 && (key.starts_with('F') || key.starts_with('f')) => {
                let n: u8 = key[1..].parse().map_err(|_| err())?;
                if !(1..=24).contains(&n) {
                    return Err(err());
                }
                KeyCodeKey::F(n)
            }
            _ => KeyCodeKey::Named(
                NAMED
                    .iter()
                    .find(|(name, _, _)| name.eq_ignore_ascii_case(key))
                    .ok_or_else(err)?
                    .1,
            ),
        };
        Ok(Self::normalise(code, mods))
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mods & CTRL != 0 {
            f.write_str("Ctrl+")?;
        }
        if self.mods & ALT != 0 {
            f.write_str("Alt+")?;
        }
        if self.mods & SHIFT != 0 {
            f.write_str("Shift+")?;
        }
        match self.code {
            KeyCodeKey::Char(' ') => f.write_str("Space"),
            KeyCodeKey::Char(c) => write!(f, "{c}"),
            KeyCodeKey::F(n) => write!(f, "F{n}"),
            KeyCodeKey::Named(n) => {
                f.write_str(NAMED.iter().find(|(_, k, _)| *k == n).map_or("?", |x| x.0))
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Keymap {
    map: HashMap<KeyChord, Command>,
}

/// Default bindings. Lowercase letters act on the current item; Ctrl+letter
/// acts on every tagged file.
const DEFAULTS: &[(&str, Command)] = &[
    ("q", Command::Quit),
    ("F10", Command::Quit),
    ("Up", Command::CursorUp),
    ("k", Command::CursorUp),
    ("Down", Command::CursorDown),
    ("j", Command::CursorDown),
    ("PageUp", Command::PageUp),
    ("PageDown", Command::PageDown),
    ("Home", Command::CursorTop),
    ("End", Command::CursorBottom),
    ("Right", Command::Expand),
    ("l", Command::Expand),
    ("Left", Command::Collapse),
    ("h", Command::Collapse),
    ("Backspace", Command::Collapse),
    ("Enter", Command::ToggleExpand),
    ("*", Command::LogBranch),
    (".", Command::ToggleHidden),
    ("Tab", Command::SwitchPane),
    ("F9", Command::TogglePanels),
    ("w", Command::TogglePanels),
    ("[", Command::SplitNarrower),
    ("]", Command::SplitWider),
    ("Space", Command::ToggleTag),
    ("t", Command::ToggleTag),
    ("a", Command::TagAll),
    ("u", Command::UntagAll),
    ("i", Command::InvertTags),
    ("Ctrl+t", Command::TagBySpec),
    ("f", Command::Filter),
    ("b", Command::BranchView),
    ("g", Command::GoToPath),
    ("/", Command::FuzzyFind),
    ("v", Command::Preview),
    ("F3", Command::Preview),
    ("s", Command::CycleSort),
    ("c", Command::Copy),
    ("m", Command::Move),
    ("r", Command::Rename),
    ("d", Command::Delete),
    ("Delete", Command::Delete),
    ("n", Command::MakeDir),
    ("Ctrl+c", Command::CopyTagged),
    ("Ctrl+x", Command::MoveTagged),
    ("Ctrl+d", Command::DeleteTagged),
    ("o", Command::Open),
    ("F5", Command::Refresh),
    ("Ctrl+r", Command::Refresh),
    ("F1", Command::Help),
    ("?", Command::Help),
];

impl Default for Keymap {
    fn default() -> Self {
        let mut km = Self {
            map: HashMap::new(),
        };
        for (key, cmd) in DEFAULTS {
            km.bind(key.parse().expect("default key binding must parse"), *cmd);
        }
        km
    }
}

impl Keymap {
    pub fn lookup(&self, ev: &KeyEvent) -> Option<Command> {
        self.map.get(&KeyChord::from_event(ev)?).copied()
    }

    pub fn bind(&mut self, chord: KeyChord, cmd: Command) {
        self.map.insert(chord, cmd);
    }

    pub fn unbind(&mut self, chord: KeyChord) {
        self.map.remove(&chord);
    }

    /// Bind from config strings, e.g. `("Ctrl+Shift+F5", "refresh")`.
    pub fn bind_str(&mut self, key: &str, command: &str) -> Result<(), String> {
        let chord: KeyChord = key.parse()?;
        let cmd: Command = command.parse()?;
        self.bind(chord, cmd);
        Ok(())
    }

    /// Keys bound to a command, sorted, for the help screen.
    pub fn keys_for(&self, cmd: Command) -> Vec<KeyChord> {
        let mut keys: Vec<KeyChord> = self
            .map
            .iter()
            .filter(|(_, c)| **c == cmd)
            .map(|(k, _)| *k)
            .collect();
        keys.sort();
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyEventState;

    fn ev(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    #[test]
    fn parse_and_display_round_trip() {
        for s in [
            "Ctrl+Shift+F5",
            "t",
            "T",
            "Space",
            "PageDown",
            "/",
            "+",
            "Ctrl++",
            "Alt+Left",
            "Ctrl+t",
        ] {
            let chord: KeyChord = s.parse().unwrap();
            assert_eq!(chord.to_string(), s, "round trip of {s}");
        }
        assert_eq!("ctrl+T".parse::<KeyChord>().unwrap().to_string(), "Ctrl+t");
        assert_eq!(
            "Shift+Tab".parse::<KeyChord>().unwrap().to_string(),
            "Shift+Tab"
        );
        for bad in ["Hyper+x", "F0", "F25", "Nope", ""] {
            assert!(bad.parse::<KeyChord>().is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn events_normalise_like_parsed_chords() {
        let km = Keymap::default();
        // Some terminals report Shift with an uppercase char; others don't.
        assert_eq!(
            km.lookup(&ev(KeyCode::Char('?'), KeyModifiers::SHIFT)),
            Some(Command::Help)
        );
        assert_eq!(
            km.lookup(&ev(KeyCode::Char('?'), KeyModifiers::NONE)),
            Some(Command::Help)
        );
        assert_eq!(
            km.lookup(&ev(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Command::CopyTagged)
        );
        assert_eq!(
            km.lookup(&ev(
                KeyCode::Char('C'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            Some(Command::CopyTagged)
        );
        assert_eq!(
            km.lookup(&ev(KeyCode::Char(' '), KeyModifiers::NONE)),
            Some(Command::ToggleTag)
        );
        assert_eq!(
            km.lookup(&ev(KeyCode::Down, KeyModifiers::NONE)),
            Some(Command::CursorDown)
        );
        assert_eq!(
            km.lookup(&ev(KeyCode::F(10), KeyModifiers::NONE)),
            Some(Command::Quit)
        );
        let mut release = ev(KeyCode::Char('q'), KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert_eq!(km.lookup(&release), None);
    }

    #[test]
    fn remap_from_strings() {
        let mut km = Keymap::default();
        km.bind_str("Ctrl+q", "quit").unwrap();
        km.unbind("q".parse().unwrap());
        assert_eq!(km.lookup(&ev(KeyCode::Char('q'), KeyModifiers::NONE)), None);
        assert_eq!(
            km.keys_for(Command::Quit)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["Ctrl+q", "F10"]
        );
        assert!(km.bind_str("x", "explode").is_err());
        assert!(km.bind_str("Bogus+x", "quit").is_err());
    }

    #[test]
    fn defaults_have_no_duplicate_keys() {
        let mut seen = std::collections::HashSet::new();
        for (k, _) in DEFAULTS {
            assert!(
                seen.insert(k.parse::<KeyChord>().unwrap()),
                "{k} bound twice"
            );
        }
    }
}

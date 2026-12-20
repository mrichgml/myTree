//! The config file: `%APPDATA%\mytree\config.toml` on Windows,
//! `$XDG_CONFIG_HOME/mytree/config.toml` (or `~/.config/mytree/config.toml`)
//! elsewhere. Every setting is optional; a missing file means defaults.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::core::sort::SortKey;
use crate::keymap::Keymap;
use crate::theme::Theme;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub general: General,
    /// `"key" = "command"`; the command `"none"` removes a default binding.
    pub keys: BTreeMap<String, String>,
    /// Colour overrides on top of the chosen theme.
    pub colors: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct General {
    pub show_hidden: bool,
    /// Tree pane width as a percentage of the screen (15 to 85).
    pub split: u16,
    pub sort: String,
    pub theme: String,
    /// "panels" (two side-by-side file panels) or "tree" (tree and file list).
    pub layout: String,
}

impl Default for General {
    fn default() -> Self {
        Self {
            show_hidden: false,
            split: 40,
            sort: "name".into(),
            theme: "dark".into(),
            layout: "panels".into(),
        }
    }
}

/// Settings ready to apply, plus any problems found while reading them.
pub struct Loaded {
    pub config: Config,
    pub keymap: Keymap,
    pub theme: Theme,
    pub sort: SortKey,
    /// Start with two panels (true) or the tree view (false).
    pub panels: bool,
    pub warnings: Vec<String>,
}

/// Where the config file lives on this OS.
pub fn path() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("mytree").join("config.toml"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|h| h.join(".config")))
            .map(|d| d.join("mytree").join("config.toml"))
    }
}

/// Read and apply the config file. Never fails: problems become warnings
/// and the defaults are used for anything that could not be read.
pub fn load(path: Option<&Path>) -> Loaded {
    let mut warnings = Vec::new();
    let config = match path.map(fs::read_to_string) {
        None => Config::default(),
        Some(Err(e)) if e.kind() == io::ErrorKind::NotFound => Config::default(),
        Some(Err(e)) => {
            warnings.push(format!("can't read config: {e}"));
            Config::default()
        }
        Some(Ok(text)) => match parse(&text) {
            Ok(c) => c,
            Err(e) => {
                warnings.push(format!("config error: {e}"));
                Config::default()
            }
        },
    };
    apply(config, warnings)
}

pub fn parse(text: &str) -> Result<Config, String> {
    toml::from_str(text).map_err(|e| e.message().to_string())
}

fn apply(config: Config, mut warnings: Vec<String>) -> Loaded {
    let mut keymap = Keymap::default();
    for (key, command) in &config.keys {
        let result = if command == "none" {
            key.parse().map(|chord| keymap.unbind(chord))
        } else {
            keymap.bind_str(key, command)
        };
        if let Err(e) = result {
            warnings.push(format!("[keys] {key}: {e}"));
        }
    }

    let mut theme = match config.general.theme.as_str() {
        "dark" => Theme::dark(),
        "light" => Theme::light(),
        other => {
            warnings.push(format!("unknown theme {other:?}; using dark"));
            Theme::dark()
        }
    };
    for (name, value) in &config.colors {
        if let Err(e) = theme.set(name, value) {
            warnings.push(format!("[colors] {name}: {e}"));
        }
    }

    let sort = match config.general.sort.as_str() {
        "name" => SortKey::Name,
        "extension" => SortKey::Extension,
        "size" => SortKey::Size,
        "date" => SortKey::Modified,
        other => {
            warnings.push(format!("unknown sort {other:?}; using name"));
            SortKey::Name
        }
    };
    let panels = match config.general.layout.as_str() {
        "panels" => true,
        "tree" => false,
        other => {
            warnings.push(format!("unknown layout {other:?}; using panels"));
            true
        }
    };
    Loaded {
        config,
        keymap,
        theme,
        sort,
        panels,
        warnings,
    }
}

/// A commented starter file listing every option.
pub const TEMPLATE: &str = r##"# myTree configuration. Every setting is optional.

[general]
show_hidden = false   # show dotfiles and hidden files
split = 40            # tree pane width in percent (15-85)
sort = "name"         # name | extension | size | date
theme = "dark"        # dark | light
layout = "panels"     # panels (two side by side) | tree

[keys]
# Remap keys: "key" = "command". Run `mytree --keys` for command names.
# Use "none" to remove a default binding.
# "Ctrl+q" = "quit"
# "q" = "none"
# "F3" = "preview"

[colors]
# Override theme colours with names (red, light-blue, ...) or "#rrggbb".
# Slots: accent, tagged, cursor-fg, error, warning, link, special
# accent = "#4ec9b0"
"##;

/// Write the starter file if none exists. Returns the path written.
pub fn init(path: &Path) -> io::Result<()> {
    if path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", path.display()),
        ));
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, TEMPLATE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::style::Color;

    #[test]
    fn template_parses_to_defaults() {
        let l = apply(parse(TEMPLATE).unwrap(), Vec::new());
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        assert_eq!(l.config.general.split, 40);
        assert_eq!(l.sort, SortKey::Name);
    }

    #[test]
    fn keys_colours_and_settings_apply() {
        let text = r##"
            [general]
            show_hidden = true
            sort = "size"
            theme = "light"
            [keys]
            "Ctrl+q" = "quit"
            "q" = "none"
            [colors]
            accent = "#ff8800"
            tagged = "light-green"
        "##;
        let l = apply(parse(text).unwrap(), Vec::new());
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        assert!(l.config.general.show_hidden);
        assert_eq!(l.sort, SortKey::Size);
        let ctrl_q = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert_eq!(l.keymap.lookup(&ctrl_q), Some(Command::Quit));
        assert_eq!(
            l.keymap
                .lookup(&KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE)),
            None
        );
        assert_eq!(l.theme.accent, Color::Rgb(0xff, 0x88, 0x00));
        assert_eq!(l.theme.tagged, Color::LightGreen);
    }

    #[test]
    fn bad_values_warn_but_still_load() {
        let text = r#"
            [general]
            theme = "neon"
            sort = "colour"
            [keys]
            "Hyper+x" = "quit"
            "x" = "explode"
            [colors]
            accent = "notacolour"
            sparkle = "red"
        "#;
        let l = apply(parse(text).unwrap(), Vec::new());
        assert_eq!(l.warnings.len(), 6, "{:?}", l.warnings);
    }

    #[test]
    fn syntax_errors_and_unknown_fields_fall_back_to_defaults() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        fs::write(&p, "[general]\nsplit = \"wide\"\n").unwrap();
        let l = load(Some(&p));
        assert_eq!(l.warnings.len(), 1);
        assert_eq!(l.config.general.split, 40);
        fs::write(&p, "[genral]\n").unwrap();
        assert_eq!(load(Some(&p)).warnings.len(), 1);
        assert!(
            load(Some(&t.path().join("missing.toml")))
                .warnings
                .is_empty()
        );
    }

    #[test]
    fn layout_tree_and_unknown() {
        let tree = apply(parse("[general]\nlayout = \"tree\"\n").unwrap(), Vec::new());
        assert!(!tree.panels);
        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);

        let unknown = apply(parse("[general]\nlayout = \"grid\"\n").unwrap(), Vec::new());
        assert!(unknown.panels);
        assert!(
            unknown
                .warnings
                .iter()
                .any(|w| w.contains("unknown layout") && w.contains("grid")),
            "{:?}",
            unknown.warnings
        );
    }

    #[test]
    fn init_writes_once() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("sub").join("config.toml");
        init(&p).unwrap();
        assert!(init(&p).is_err());
        assert!(load(Some(&p)).warnings.is_empty());
    }
}

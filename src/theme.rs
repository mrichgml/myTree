//! Colour themes.

use ratatui::style::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// Focused borders, key hints, the cursor bar.
    pub accent: Color,
    /// Text on the cursor bar.
    pub cursor_fg: Color,
    pub tagged: Color,
    pub error: Color,
    pub warning: Color,
    /// Symlinks and junctions.
    pub link: Color,
    /// Devices, sockets and unreadable entries.
    pub special: Color,
}

impl Theme {
    /// For dark terminal backgrounds (the default).
    pub fn dark() -> Self {
        Self {
            accent: Color::Cyan,
            cursor_fg: Color::Black,
            tagged: Color::Yellow,
            error: Color::Red,
            warning: Color::Yellow,
            link: Color::Cyan,
            special: Color::Magenta,
        }
    }

    /// For light terminal backgrounds.
    pub fn light() -> Self {
        Self {
            accent: Color::Blue,
            cursor_fg: Color::White,
            tagged: Color::Magenta,
            error: Color::Red,
            warning: Color::Rgb(0xb0, 0x60, 0x00),
            link: Color::Blue,
            special: Color::Magenta,
        }
    }

    /// Set one colour slot by name from a config value.
    pub fn set(&mut self, slot: &str, value: &str) -> Result<(), String> {
        let color = parse_color(value)?;
        let target = match slot {
            "accent" => &mut self.accent,
            "cursor-fg" => &mut self.cursor_fg,
            "tagged" => &mut self.tagged,
            "error" => &mut self.error,
            "warning" => &mut self.warning,
            "link" => &mut self.link,
            "special" => &mut self.special,
            _ => return Err(format!("unknown colour slot {slot:?}")),
        };
        *target = color;
        Ok(())
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

/// `#rrggbb` or one of the 16 terminal colour names (`light-blue`, `gray`).
pub fn parse_color(s: &str) -> Result<Color, String> {
    if let Some(hex) = s.strip_prefix('#')
        && hex.len() == 6
        && let Ok(v) = u32::from_str_radix(hex, 16)
    {
        return Ok(Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8));
    }
    let name = s.to_ascii_lowercase().replace(['_', ' '], "-");
    Ok(match name.as_str() {
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "cyan" => Color::Cyan,
        "gray" | "grey" => Color::Gray,
        "dark-gray" | "dark-grey" => Color::DarkGray,
        "light-red" => Color::LightRed,
        "light-green" => Color::LightGreen,
        "light-yellow" => Color::LightYellow,
        "light-blue" => Color::LightBlue,
        "light-magenta" => Color::LightMagenta,
        "light-cyan" => Color::LightCyan,
        "white" => Color::White,
        _ => return Err(format!("{s:?} is not a colour (use a name or #rrggbb)")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(parse_color("#0a0B0c"), Ok(Color::Rgb(10, 11, 12)));
        assert_eq!(parse_color("Light_Blue"), Ok(Color::LightBlue));
        assert_eq!(parse_color("grey"), Ok(Color::Gray));
        assert!(parse_color("#12345").is_err());
        assert!(parse_color("plaid").is_err());
        let mut t = Theme::light();
        assert!(t.set("accent", "red").is_ok());
        assert!(t.set("nope", "red").is_err());
        assert_eq!(t.accent, Color::Red);
    }
}

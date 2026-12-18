//! A read-only file viewer: text as lines, binary files as a hex dump.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Read at most this much; enough to look at, small enough to be instant.
pub const MAX_BYTES: usize = 512 * 1024;
const HEX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub path: PathBuf,
    pub lines: Vec<String>,
    pub scroll: usize,
    /// "binary file, hex view", "first 512 KiB shown", or an error.
    pub note: Option<String>,
}

impl Preview {
    pub fn load(path: &Path) -> Self {
        let mut buf = Vec::new();
        let read =
            File::open(path).and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_end(&mut buf));
        if let Err(e) = read {
            return Self {
                path: path.to_path_buf(),
                lines: Vec::new(),
                scroll: 0,
                note: Some(format!("can't read: {e}")),
            };
        }
        let truncated = buf.len() > MAX_BYTES;
        buf.truncate(MAX_BYTES);

        let (lines, mut note) = if is_binary(&buf) {
            buf.truncate(HEX_BYTES);
            (hex_lines(&buf), Some("binary file, hex view".to_string()))
        } else {
            (text_lines(&buf), None)
        };
        if truncated {
            let shown = if note.is_some() { HEX_BYTES } else { MAX_BYTES } / 1024;
            note = Some(match note {
                Some(n) => format!("{n}, first {shown} KiB"),
                None => format!("first {shown} KiB shown"),
            });
        }
        Self {
            path: path.to_path_buf(),
            lines,
            scroll: 0,
            note,
        }
    }

    pub fn scroll_by(&mut self, delta: isize, page: usize) {
        let max = self.lines.len().saturating_sub(page.max(1)) as isize;
        self.scroll = (self.scroll as isize + delta).clamp(0, max.max(0)) as usize;
    }
}

/// NUL bytes or mostly-invalid UTF-8 in the first 8 KiB means binary.
fn is_binary(buf: &[u8]) -> bool {
    let head = &buf[..buf.len().min(8192)];
    if head.contains(&0) {
        return true;
    }
    let text = String::from_utf8_lossy(head);
    let bad = text
        .chars()
        .filter(|&c| c == char::REPLACEMENT_CHARACTER)
        .count();
    bad * 20 > text.chars().count().max(1)
}

fn text_lines(buf: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(buf);
    // A UTF-8 byte-order mark is not content.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    text.lines()
        .map(|l| {
            l.chars()
                .map(|c| {
                    if c == '\t' {
                        "    ".to_string()
                    } else if c.is_control() {
                        "·".to_string()
                    } else {
                        c.to_string()
                    }
                })
                .collect()
        })
        .collect()
}

fn hex_lines(buf: &[u8]) -> Vec<String> {
    buf.chunks(16)
        .enumerate()
        .map(|(i, chunk)| {
            let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
            let ascii: String = chunk
                .iter()
                .map(|&b| {
                    if b.is_ascii_graphic() || b == b' ' {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            format!("{:08x}  {:<47}  {ascii}", i * 16, hex.join(" "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn text_binary_and_large_files() {
        let t = tempfile::tempdir().unwrap();
        let txt = t.path().join("a.txt");
        fs::write(&txt, "\u{feff}one\r\n\ttwo\nthree").unwrap();
        let p = Preview::load(&txt);
        assert_eq!(p.lines, ["one", "    two", "three"]);
        assert_eq!(p.note, None);

        let bin = t.path().join("a.bin");
        fs::write(&bin, [0u8, 1, 2, b'A', b'B', 255]).unwrap();
        let p = Preview::load(&bin);
        assert_eq!(p.note.as_deref(), Some("binary file, hex view"));
        assert!(
            p.lines[0].starts_with("00000000  00 01 02 41 42 ff"),
            "{}",
            p.lines[0]
        );
        assert!(p.lines[0].ends_with("...AB."));

        let big = t.path().join("big.log");
        fs::write(&big, "line\n".repeat(200_000)).unwrap();
        let mut p = Preview::load(&big);
        assert_eq!(p.note.as_deref(), Some("first 512 KiB shown"));
        p.scroll_by(1_000_000, 20);
        assert_eq!(p.scroll, p.lines.len() - 20);
        p.scroll_by(-5_000_000, 20);
        assert_eq!(p.scroll, 0);

        let missing = Preview::load(&t.path().join("nope"));
        assert!(missing.note.unwrap().starts_with("can't read"));
    }
}

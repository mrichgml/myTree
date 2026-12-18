//! Rendering. Draws purely from `App` state so it can be snapshot-tested with
//! ratatui's `TestBackend`.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::App;

/// Strings that commonly break terminal layouts. Each is padded to the same
/// display width and followed by a bar, so a misaligned bar shows the terminal
/// disagrees with `unicode-width` about how wide the text is.
pub const WIDTH_SAMPLES: &[&str] = &[
    "plain ascii.txt",
    "café précomposé.md",
    "cafe\u{301} combining.md",
    "日本語のファイル.txt",
    "한국어 문서.hwp",
    "Ελληνικά.pdf",
    "Русский.docx",
    "📁 folder emoji",
    "🧑‍💻 zwj sequence",
];

/// Display column where the alignment bar is drawn.
pub const SAMPLE_COLUMN: usize = 24;

/// Width of the label column in the terminal info pane.
const LABEL_WIDTH: usize = 18;

pub fn draw(frame: &mut Frame, app: &App) {
    let [title, body, status] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    draw_title(frame, title, app);

    let [top, bottom] =
        Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(body);
    let [info, events] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(top);

    draw_info(frame, info, app);
    draw_events(frame, events, app);
    draw_widths(frame, bottom);
    draw_status(frame, status);
}

fn draw_title(frame: &mut Frame, area: Rect, app: &App) {
    let left = Span::styled(" myTree ", Style::new().bold().reversed());
    let mid = Span::raw(" phase 0 terminal check");
    let size = format!("{}x{} ", app.width, app.height);
    let [l, r] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(size.len() as u16)]).areas(area);
    frame.render_widget(Line::from(vec![left, mid]), l);
    frame.render_widget(Line::from(size).right_aligned(), r);
}

fn pane(title: &str) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .title(Span::styled(format!(" {title} "), Style::new().bold()))
}

fn draw_info(frame: &mut Frame, area: Rect, app: &App) {
    let size = format!("{}x{}", app.width, app.height);
    let resizes = app.resize_count.to_string();
    let rows = [("Size", &size), ("Resizes", &resizes)]
        .into_iter()
        .chain(app.info.iter().map(|(k, v)| (*k, v)));
    let mut lines: Vec<Line> = rows
        .map(|(k, v)| {
            Line::from(vec![
                Span::raw(format!("{k:<LABEL_WIDTH$}")).dim(),
                Span::raw(v.clone()),
            ])
        })
        .collect();
    lines.push(Line::default());
    lines.push(Line::from(colour_swatch_16()));
    lines.push(Line::from(colour_swatch_rgb(24)));
    frame.render_widget(Paragraph::new(lines).block(pane("Terminal")), area);
}

fn colour_swatch_16() -> Vec<Span<'static>> {
    use Color::*;
    [
        Black,
        Red,
        Green,
        Yellow,
        Blue,
        Magenta,
        Cyan,
        Gray,
        DarkGray,
        LightRed,
        LightGreen,
        LightYellow,
        LightBlue,
        LightMagenta,
        LightCyan,
        White,
    ]
    .into_iter()
    .map(|c| Span::styled("  ", Style::new().bg(c)))
    .collect()
}

/// A red-to-blue gradient; banding or wrong hues mean no true-colour support.
fn colour_swatch_rgb(steps: u8) -> Vec<Span<'static>> {
    (0..steps)
        .map(|i| {
            let t = u16::from(i) * 255 / u16::from(steps.max(2) - 1);
            let t = t as u8;
            Span::styled(" ", Style::new().bg(Color::Rgb(255 - t, 64, t)))
        })
        .collect()
}

fn draw_events(frame: &mut Frame, area: Rect, app: &App) {
    let lines: Vec<Line> = if app.events.is_empty() {
        vec![Line::from("Press keys, click, scroll, paste or resize.").italic()]
    } else {
        app.events
            .iter()
            .rev()
            .map(|e| Line::from(e.as_str()))
            .collect()
    };
    frame.render_widget(
        Paragraph::new(lines).block(pane("Events (newest first)")),
        area,
    );
}

fn draw_widths(frame: &mut Frame, area: Rect) {
    let lines: Vec<Line> = WIDTH_SAMPLES
        .iter()
        .map(|s| {
            let w = s.width();
            let pad = SAMPLE_COLUMN.saturating_sub(w);
            Line::from(vec![
                Span::raw(*s),
                Span::raw(" ".repeat(pad)),
                Span::styled("│", Style::new().fg(Color::Cyan)),
                Span::styled(
                    format!(" width {w}"),
                    Style::new().add_modifier(Modifier::DIM),
                ),
            ])
        })
        .collect();
    frame.render_widget(
        Paragraph::new(lines).block(pane("Wide characters: bars should line up")),
        area,
    );
}

fn draw_status(frame: &mut Frame, area: Rect) {
    let hint = |k: &'static str, d: &'static str| {
        [
            Span::styled(k, Style::new().bold().reversed()),
            Span::raw(format!(" {d}  ")),
        ]
    };
    let mut spans = Vec::new();
    spans.extend(hint("q", "quit"));
    spans.extend(hint("Esc", "quit"));
    spans.push(Span::raw("Try keys, mouse, resize and paste"));
    frame.render_widget(Line::from(spans), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

    fn render(app: &App, w: u16, h: u16) -> ratatui::buffer::Buffer {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, app)).unwrap();
        term.backend().buffer().clone()
    }

    fn row(buf: &ratatui::buffer::Buffer, y: u16) -> String {
        (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
    }

    fn all_text(buf: &ratatui::buffer::Buffer) -> String {
        (0..buf.area.height)
            .map(|y| row(buf, y))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn draws_title_panes_and_status_at_80x24() {
        let app = App::new(80, 24);
        let buf = render(&app, 80, 24);
        let text = all_text(&buf);
        assert!(row(&buf, 0).starts_with(" myTree "));
        assert!(row(&buf, 0).trim_end().ends_with("80x24"));
        for title in [
            "Terminal",
            "Events (newest first)",
            "Wide characters",
            "Size              80x24",
        ] {
            assert!(text.contains(title), "missing {title:?}\n{text}");
        }
        assert!(row(&buf, 23).starts_with("q quit"));
    }

    #[test]
    fn events_show_newest_first() {
        let mut app = App::new(100, 30);
        for c in ['a', 'b'] {
            app.handle_event(&Event::Key(KeyEvent::new(
                KeyCode::Char(c),
                KeyModifiers::NONE,
            )));
        }
        let text = all_text(&render(&app, 100, 30));
        let a = text.find("key a").unwrap();
        let b = text.find("key b").unwrap();
        assert!(b < a, "newest event should be listed first");
    }

    #[test]
    fn width_samples_bars_align_in_the_buffer() {
        // ratatui lays out cells with the same width rules we pad with, so in
        // the buffer every bar must land in the same column.
        let buf = render(&App::new(100, 40), 100, 40);
        let mut cols = Vec::new();
        for y in 0..buf.area.height {
            let bar = (0..buf.area.width)
                .find(|&x| buf[(x, y)].symbol() == "│" && buf[(x, y)].fg == Color::Cyan);
            cols.extend(bar);
        }
        assert_eq!(cols.len(), WIDTH_SAMPLES.len());
        assert!(
            cols.windows(2).all(|w| w[0] == w[1]),
            "bars misaligned: {cols:?}"
        );
    }

    #[test]
    fn survives_tiny_terminals() {
        for (w, h) in [(1, 1), (10, 3), (20, 5)] {
            render(&App::new(w, h), w, h);
        }
    }
}

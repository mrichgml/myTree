//! Rendering. Reads app state; records pane geometry and scroll offsets back
//! into the app so scrolling and mouse clicks line up with what was drawn.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use super::format::{date_time, fit, grouped, human_size, truncate, truncate_left};
use super::{App, Mode};
use crate::command::Command;
use crate::core::nav::{Focus, Navigator};
use crate::core::sort::SortKey;
use crate::core::tree::{LoadState, NodeId, Tree};
use crate::theme::Theme;
use crate::vfs::{Entry, EntryKind};

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [title, body, info, status] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    app.body_height = usize::from(body.height);

    if app.dual {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                .areas(body);
        // Mouse hit-testing treats the left panel as tree_area and the right
        // as file_area, matching the field names used by the tree view.
        app.tree_area = left;
        app.file_area = right;
        let active = if app.left_active { left } else { right };
        app.nav.page = usize::from(active.height.saturating_sub(3)).max(1);

        draw_title(frame, title, app);
        let th = app.theme;
        if app.left_active {
            draw_files(
                frame,
                left,
                &app.nav,
                &app.filter_text,
                &mut app.file_offset,
                true,
                th,
            );
            draw_files(
                frame,
                right,
                &app.other,
                &app.other_filter,
                &mut app.other_offset,
                false,
                th,
            );
        } else {
            draw_files(
                frame,
                left,
                &app.other,
                &app.other_filter,
                &mut app.other_offset,
                false,
                th,
            );
            draw_files(
                frame,
                right,
                &app.nav,
                &app.filter_text,
                &mut app.file_offset,
                true,
                th,
            );
        }
    } else {
        let [tree_area, file_area] =
            Layout::horizontal([Constraint::Percentage(app.split), Constraint::Min(0)]).areas(body);
        app.tree_area = tree_area;
        app.file_area = file_area;

        // Paging moves by one screenful of the focused pane.
        let pane = if app.nav.focus == Focus::Tree {
            tree_area
        } else {
            file_area
        };
        app.nav.page = usize::from(pane.height.saturating_sub(3)).max(1);

        draw_title(frame, title, app);
        draw_tree(frame, tree_area, app);
        let focused = app.nav.focus == Focus::Files;
        let th = app.theme;
        draw_files(
            frame,
            file_area,
            &app.nav,
            &app.filter_text,
            &mut app.file_offset,
            focused,
            th,
        );
    }
    draw_info(frame, info, app);
    draw_status(frame, status, app);
    match &app.mode {
        Mode::Help { scroll } => draw_help(frame, app, *scroll),
        Mode::Conflict { path } => draw_conflict(frame, path, app.theme),
        Mode::Find(f) => draw_find(frame, f, app.theme),
        Mode::Preview(p) => draw_preview(frame, body, p, app.theme),
        _ => {}
    }
}

fn draw_find(frame: &mut Frame, f: &super::find::Find, th: Theme) {
    let area = frame.area();
    let w = area.width.saturating_sub(8).min(90);
    let h = area.height.saturating_sub(4).min(24);
    if w < 10 || h < 5 {
        return;
    }
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    frame.render_widget(Clear, popup);
    let footer = format!(
        " {} of {} · ↑↓ select · Enter go · Esc close ",
        f.results.len(),
        f.candidates.len()
    );
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(th.accent))
        .title(Span::styled(" Find ", Style::new().fg(th.accent).bold()))
        .title_bottom(Line::from(footer).right_aligned());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [input, list] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(inner);
    let prompt = "> ";
    frame.render_widget(
        Line::from(vec![
            Span::styled(prompt, Style::new().fg(th.accent).bold()),
            Span::raw(f.query.clone()),
        ]),
        input,
    );
    let x = input.x + (prompt.width() + f.query.width()) as u16;
    frame.set_cursor_position(Position::new(
        x.min(input.right().saturating_sub(1)),
        input.y,
    ));

    let height = usize::from(list.height);
    let offset = f.selected.saturating_sub(height.saturating_sub(1));
    let width = usize::from(list.width);
    let lines: Vec<Line> = f
        .results
        .iter()
        .enumerate()
        .skip(offset)
        .take(height)
        .map(|(i, &c)| {
            let hit = &f.candidates[c];
            let sep = std::path::MAIN_SEPARATOR;
            let label = if hit.is_dir {
                format!("{}{sep}", hit.rel)
            } else {
                hit.rel.clone()
            };
            let text = fit(&truncate_left(&label, width), width);
            let style = if i == f.selected {
                cursor_style(true, th)
            } else if hit.is_dir {
                Style::new().bold()
            } else {
                Style::new()
            };
            Line::styled(text, style)
        })
        .collect();
    if lines.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from("No matches. Only folders already read are searched; press * first to read everything.").dim()),
            list,
        );
    } else {
        frame.render_widget(Paragraph::new(lines), list);
    }
}

fn draw_preview(frame: &mut Frame, area: Rect, p: &super::preview::Preview, th: Theme) {
    frame.render_widget(Clear, area);
    let name = p
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut title = format!(" {name} ");
    if let Some(n) = &p.note {
        title.push_str(&format!("· {n} "));
    }
    let footer = format!(
        " {}/{} · ↑↓ PgUp PgDn Home End · any other key closes ",
        (p.scroll + 1).min(p.lines.len()),
        p.lines.len()
    );
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(th.accent))
        .title(Span::styled(title, Style::new().fg(th.accent).bold()))
        .title_bottom(Line::from(footer).right_aligned());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let num_w = p.lines.len().max(1).to_string().len();
    let text_w = usize::from(inner.width).saturating_sub(num_w + 1);
    let lines: Vec<Line> = p
        .lines
        .iter()
        .enumerate()
        .skip(p.scroll)
        .take(usize::from(inner.height))
        .map(|(i, l)| {
            Line::from(vec![
                Span::styled(format!("{:>num_w$} ", i + 1), Style::new().dim()),
                Span::raw(truncate(l, text_w)),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_progress(frame: &mut Frame, area: Rect, job: &super::ops::RunningJob, th: Theme) {
    let p = &job.progress;
    let pct = (p.fraction() * 100.0).round().clamp(0.0, 100.0) as usize;
    const BAR: usize = 20;
    let filled = pct * BAR / 100;
    let name = p
        .current
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let head = format!(" {} {pct:>3}% ", job.kind().verb());
    let tail = format!(" {}/{} files  ", p.files_done, p.files_total);
    let hint = " Esc cancel";
    let used = head.width() + BAR + tail.width() + hint.width();
    let name = truncate(&name, usize::from(area.width).saturating_sub(used + 1));
    frame.render_widget(
        Line::from(vec![
            Span::styled(head, Style::new().fg(th.accent).bold()),
            Span::styled("█".repeat(filled), Style::new().fg(th.accent)),
            Span::styled("░".repeat(BAR - filled), Style::new().dim()),
            Span::raw(tail),
            Span::raw(name),
            Span::raw(" "),
            Span::styled(hint, Style::new().dim()),
        ]),
        area,
    );
}

fn draw_conflict(frame: &mut Frame, path: &std::path::Path, th: Theme) {
    let area = frame.area();
    let w = area.width.saturating_sub(4).min(64);
    let h = 7.min(area.height);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(th.warning))
        .title(Span::styled(
            " Already exists ",
            Style::new().fg(th.warning).bold(),
        ));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let inner_w = usize::from(inner.width);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = path
        .parent()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let key = |k: &'static str| Span::styled(k, Style::new().fg(th.accent).bold());
    let lines = vec![
        Line::from(truncate(&name, inner_w)).bold(),
        Line::from(truncate_left(&format!("in {dir}"), inner_w)).dim(),
        Line::default(),
        Line::from(vec![
            key("o"),
            Span::raw(" overwrite  "),
            key("s"),
            Span::raw(" skip  "),
            key("Esc"),
            Span::raw(" cancel job"),
        ]),
        Line::from(vec![
            key("O"),
            Span::raw(" overwrite all  "),
            key("S"),
            Span::raw(" skip all"),
        ]),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

pub(crate) fn sort_label(nav: &Navigator) -> String {
    let key = match nav.tree.sort.key {
        SortKey::Name => "name",
        SortKey::Extension => "extension",
        SortKey::Size => "size",
        SortKey::Modified => "date",
    };
    let dir = if nav.tree.sort.descending { " ↓" } else { "" };
    format!("{key}{dir}")
}

fn draw_title(frame: &mut Frame, area: Rect, app: &App) {
    let th = app.theme;
    let mut right = format!(" sort: {} ", sort_label(&app.nav));
    if !app.nav.tags.is_empty() {
        right = format!(" {} tagged │{right}", app.nav.tags.len());
    }
    let right_w = right.width() as u16;
    let [l, r] = Layout::horizontal([Constraint::Min(0), Constraint::Length(right_w)]).areas(area);
    let brand = " myTree ";
    let path_w = usize::from(l.width).saturating_sub(brand.len() + 1);
    let path = truncate_left(&app.nav.current_dir().display().to_string(), path_w);
    frame.render_widget(
        Line::from(vec![
            Span::styled(brand, Style::new().bold().fg(th.cursor_fg).bg(th.accent)),
            Span::raw(" "),
            Span::raw(path).bold(),
        ]),
        l,
    );
    frame.render_widget(Line::from(right).dim(), r);
}

fn pane_block(title: String, focused: bool, th: Theme) -> Block<'static> {
    let border = if focused {
        Style::new().fg(th.accent)
    } else {
        Style::new().dim()
    };
    let title_style = if focused {
        Style::new().fg(th.accent).bold()
    } else {
        Style::new().bold()
    };
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border)
        .title(Span::styled(title, title_style))
}

fn cursor_style(focused: bool, th: Theme) -> Style {
    if focused {
        Style::new().fg(th.cursor_fg).bg(th.accent)
    } else {
        Style::new().add_modifier(Modifier::REVERSED | Modifier::DIM)
    }
}

/// Keep `cursor` inside a window of `height` rows starting at `offset`.
fn scroll(offset: usize, cursor: usize, height: usize) -> usize {
    if height == 0 {
        0
    } else if cursor < offset {
        cursor
    } else if cursor >= offset + height {
        cursor + 1 - height
    } else {
        offset
    }
}

fn draw_tree(frame: &mut Frame, area: Rect, app: &mut App) {
    let th = app.theme;
    let focused = app.nav.focus == Focus::Tree;
    let block = pane_block(" Tree ".into(), focused, th);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let visible = app.nav.tree.visible();
    let row = app.nav.tree_row();
    let height = usize::from(inner.height);
    app.tree_offset =
        scroll(app.tree_offset, row, height).min(visible.len().saturating_sub(height.max(1)));

    let tree = &app.nav.tree;
    let width = usize::from(inner.width);
    let lines: Vec<Line> = visible
        .iter()
        .enumerate()
        .skip(app.tree_offset)
        .take(height)
        .map(|(i, &id)| {
            let node = tree.node(id);
            let marker = if node.expanded && tree.has_children(id) {
                "-"
            } else if tree.has_children(id) {
                "+"
            } else {
                " "
            };
            let prefix = format!("{}{marker} ", tree_prefix(tree, id));
            let name_w = width.saturating_sub(prefix.width());
            let mut name = node.entry.name.clone();
            let mut style = Style::new();
            if let LoadState::Failed(_) = node.state {
                name.push_str(" (unreadable)");
                style = style.fg(th.error);
            }
            if node.entry.hidden {
                style = style.dim();
            }
            if i == row {
                style = cursor_style(focused, th);
            }
            Line::from(vec![
                Span::raw(prefix).dim(),
                Span::styled(fit(&name, name_w), style),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Tree guide lines for a node: `│ ` for ancestors with later siblings,
/// then `├─` or `└─` for the node itself. The root has none.
fn tree_prefix(tree: &Tree, id: NodeId) -> String {
    let mut parts = Vec::new();
    let mut cur = id;
    let mut first = true;
    while let Some(parent) = tree.node(cur).parent {
        let last = tree
            .node(parent)
            .children
            .iter()
            .rev()
            .find(|&&c| tree.is_shown(c))
            == Some(&cur);
        parts.push(match (first, last) {
            (true, true) => "└─",
            (true, false) => "├─",
            (false, true) => "  ",
            (false, false) => "│ ",
        });
        first = false;
        cur = parent;
    }
    parts.reverse();
    parts.concat()
}

fn draw_files(
    frame: &mut Frame,
    area: Rect,
    nav: &Navigator,
    filter_text: &str,
    offset: &mut usize,
    focused: bool,
    th: Theme,
) {
    let files = nav.files();
    let mut title = if nav.panel {
        let path = nav.current_dir().display().to_string();
        let count = format!(" ({}) ", files.len());
        let path_w = usize::from(area.width).saturating_sub(count.len() + 3);
        format!(" {}{count}", truncate_left(&path, path_w))
    } else {
        format!(" Files ({}) ", files.len())
    };
    if nav.branch_view {
        title.push_str("· branch ");
    }
    if !filter_text.is_empty() {
        title.push_str(&format!("· {filter_text} "));
    }
    let block = pane_block(title, focused, th);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let node = nav.tree.node(nav.cursor());
    if files.is_empty() {
        let (msg, style) = match &node.state {
            LoadState::Failed(e) => (
                format!("Can't read this directory: {e}"),
                Style::new().fg(th.error),
            ),
            _ if !filter_text.is_empty() => {
                (format!("No files match {filter_text}"), Style::new().dim())
            }
            _ => ("No files".to_string(), Style::new().dim()),
        };
        frame.render_widget(Paragraph::new(Line::styled(msg, style)), inner);
        return;
    }

    let height = usize::from(inner.height);
    let cursor = nav.file_cursor();
    *offset = scroll(*offset, cursor, height).min(files.len().saturating_sub(height.max(1)));

    let width = usize::from(inner.width);
    let show_date = width >= 48;
    let fixed = 2 + 1 + 6 + if show_date { 2 + 16 } else { 0 };
    let name_w = width.saturating_sub(fixed);
    let base = &node.entry.path;

    let lines: Vec<Line> = files
        .iter()
        .enumerate()
        .skip(*offset)
        .take(height)
        .map(|(i, e)| {
            let tagged = nav.tags.is_tagged(&e.path);
            let label = if nav.branch_view {
                e.path
                    .strip_prefix(base)
                    .unwrap_or(&e.path)
                    .display()
                    .to_string()
            } else {
                e.name.clone()
            };
            let mut style = entry_style(e, th);
            if e.is_dir() {
                style = style.bold();
            }
            if tagged {
                style = style.fg(th.tagged).bold();
            }
            if i == cursor {
                style = cursor_style(focused, th);
            }
            let size = match e.kind {
                _ if e.name == ".." => "...".into(),
                EntryKind::Dir => "dir".into(),
                EntryKind::File => human_size(e.size),
                EntryKind::Symlink { .. } => "link".into(),
                _ => String::new(),
            };
            let mut text = format!(
                "{}{} {size:>6}",
                if tagged { "■ " } else { "  " },
                fit(&label, name_w)
            );
            if show_date {
                text.push_str("  ");
                text.push_str(&date_time(e.modified));
            }
            Line::styled(text, style)
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

fn entry_style(e: &Entry, th: Theme) -> Style {
    let s = match e.kind {
        EntryKind::Symlink { .. } => Style::new().fg(th.link),
        EntryKind::Other => Style::new().fg(th.special),
        _ => Style::new(),
    };
    if e.hidden { s.dim() } else { s }
}

fn draw_info(frame: &mut Frame, area: Rect, app: &App) {
    let nav = &app.nav;
    let text = match (nav.focus, nav.current_file()) {
        (Focus::Files, Some(e)) => {
            let mut attrs = String::new();
            if e.readonly {
                attrs.push('R');
            }
            if e.hidden {
                attrs.push('H');
            }
            if matches!(e.kind, EntryKind::Symlink { .. }) {
                attrs.push('L');
            }
            format!(
                " {}  {} bytes  {}  {}",
                e.path.display(),
                grouped(e.size),
                date_time(e.modified),
                if attrs.is_empty() { "-".into() } else { attrs }
            )
        }
        _ => {
            let files = nav.files();
            let bytes: u64 = files.iter().map(|e| e.size).sum();
            let tagged: Vec<_> = files
                .iter()
                .filter(|e| nav.tags.is_tagged(&e.path))
                .collect();
            let tagged_bytes: u64 = tagged.iter().map(|e| e.size).sum();
            format!(
                " {} files, {} bytes   tagged here: {} files, {} bytes",
                grouped(files.len() as u64),
                grouped(bytes),
                grouped(tagged.len() as u64),
                grouped(tagged_bytes)
            )
        }
    };
    frame.render_widget(
        Line::from(truncate(&text, usize::from(area.width))).style(Style::new().reversed().dim()),
        area,
    );
}

fn draw_status(frame: &mut Frame, area: Rect, app: &App) {
    let th = app.theme;
    if let Mode::Prompt(p) = &app.mode {
        let label = format!(" {}: ", p.kind.label());
        let before: String = p.input.chars().take(p.cursor).collect();
        frame.render_widget(
            Line::from(vec![
                Span::styled(label.clone(), Style::new().fg(th.accent).bold()),
                Span::raw(p.input.clone()),
            ]),
            area,
        );
        let x = area.x + (label.width() + before.width()) as u16;
        frame.set_cursor_position(Position::new(x.min(area.right().saturating_sub(1)), area.y));
        return;
    }
    if let Mode::Confirm(c) = &app.mode {
        frame.render_widget(
            Line::from(vec![
                Span::styled(
                    format!(" {} ", c.question),
                    Style::new().fg(th.warning).bold(),
                ),
                Span::styled("y", Style::new().fg(th.accent).bold()),
                Span::raw(" yes  "),
                Span::styled("n", Style::new().fg(th.accent).bold()),
                Span::raw(" no"),
            ]),
            area,
        );
        return;
    }
    if let Some(job) = &app.job {
        draw_progress(frame, area, job, app.theme);
        return;
    }
    if let Some((msg, error)) = &app.message {
        let style = if *error {
            Style::new().fg(th.error).bold()
        } else {
            Style::new().fg(th.accent)
        };
        frame.render_widget(Line::styled(format!(" {msg}"), style), area);
        return;
    }
    let hints: &[(&str, &str)] = if app.dual {
        &[
            ("Tab", "panel"),
            ("Enter", "open"),
            ("Bksp", "up"),
            ("Space", "tag"),
            ("c", "copy"),
            ("m", "move"),
            ("F9", "tree"),
            ("?", "help"),
            ("q", "quit"),
        ]
    } else {
        &[
            ("Tab", "pane"),
            ("Space", "tag"),
            ("f", "filter"),
            ("b", "branch"),
            ("g", "go to"),
            ("s", "sort"),
            ("*", "log all"),
            ("F9", "panels"),
            ("?", "help"),
            ("q", "quit"),
        ]
    };
    let mut spans = vec![Span::raw(" ")];
    for (k, d) in hints {
        spans.push(Span::styled(*k, Style::new().fg(th.accent).bold()));
        spans.push(Span::raw(format!(" {d}  ")));
    }
    frame.render_widget(Line::from(spans), area);
}

fn draw_help(frame: &mut Frame, app: &App, scroll: usize) {
    let th = app.theme;
    let area = frame.area();
    let w = area.width.saturating_sub(8).min(84);
    let h = area.height.saturating_sub(4);
    let popup = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    );
    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(th.accent))
        .title(Span::styled(" Keys ", Style::new().fg(th.accent).bold()))
        .title_bottom(Line::from(" ↑↓ scroll · any other key closes ").right_aligned());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let lines: Vec<Line> = Command::ALL
        .iter()
        .skip(scroll)
        .map(|&c| {
            let keys: Vec<String> = app
                .keymap
                .keys_for(c)
                .iter()
                .map(ToString::to_string)
                .collect();
            let keys = if keys.is_empty() {
                "—".to_string()
            } else {
                keys.join(", ")
            };
            Line::from(vec![
                Span::styled(fit(&keys, 18), Style::new().fg(th.accent).bold()),
                Span::raw(c.help()),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

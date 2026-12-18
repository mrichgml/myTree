//! myTree: a keyboard-driven console file manager.
//!
//! Phase 0 spike: proves that drawing, key and mouse input, resize handling
//! and wide-character rendering behave the same on Windows, macOS and Linux.

mod app;
mod ui;

use std::io::stdout;
use std::time::Duration;

use anyhow::Result;
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture};
use ratatui::crossterm::execute;

use app::{App, Control};

fn main() -> Result<()> {
    // ratatui::init enters the alternate screen, enables raw mode and installs
    // a panic hook that restores the terminal before printing the panic.
    let mut terminal = ratatui::init();
    execute!(stdout(), EnableMouseCapture)?;

    let result = run(&mut terminal);

    // Always restore, even if the loop returned an error.
    let _ = execute!(stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

fn run(terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    let size = terminal.size()?;
    let mut app = App::new(size.width, size.height);
    app.detect_environment();

    loop {
        terminal.draw(|frame| ui::draw(frame, &app))?;

        // Poll with a timeout so later phases can service background messages
        // between key presses without blocking the UI.
        if event::poll(Duration::from_millis(250))? {
            let ev = event::read()?;
            if app.handle_event(&ev) == Control::Quit {
                return Ok(());
            }
        }
    }
}

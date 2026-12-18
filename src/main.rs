//! myTree: a keyboard-driven console file manager.
//!
//! The default screen is still the phase 0 terminal check, which proves that
//! drawing, key and mouse input, resize handling and wide-character rendering
//! behave the same on Windows, macOS and Linux. `--log <dir>` exercises the
//! phase 1 tree model headless.

mod app;
mod ui;

use std::io::stdout;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture};
use ratatui::crossterm::execute;

use app::{App, Control};

const USAGE: &str = "usage: mytree [--log <dir>] [--keys]";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => run_terminal_check(),
        [flag, dir] if flag == "--log" => log_headless(PathBuf::from(dir)),
        [flag] if flag == "--keys" => {
            print_keys();
            Ok(())
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        _ => anyhow::bail!("{USAGE}"),
    }
}

/// Read every directory under `dir` and print totals.
fn log_headless(dir: PathBuf) -> Result<()> {
    use mytree::core::tree::Tree;
    use mytree::vfs::LocalFs;

    let start = Instant::now();
    let mut tree = Tree::open(Arc::new(LocalFs), &dir)?;
    let mut last = Instant::now();
    let stats = tree.log_branch(tree.root(), |s| {
        if last.elapsed() > Duration::from_millis(500) {
            eprint!("\r{} dirs, {} files...", s.dirs, s.files);
            last = Instant::now();
        }
        true
    });
    eprint!("\r");
    println!("{}", dir.display());
    println!("  directories  {}", stats.dirs);
    println!("  files        {}", stats.files);
    println!("  bytes        {}", stats.bytes);
    println!("  unreadable   {}", stats.errors);
    println!("  time         {:.2?}", start.elapsed());
    Ok(())
}

/// Print the default key bindings.
fn print_keys() {
    use mytree::command::Command;
    use mytree::keymap::Keymap;

    let km = Keymap::default();
    for &cmd in Command::ALL {
        let keys: Vec<String> = km.keys_for(cmd).iter().map(ToString::to_string).collect();
        println!("{:<16} {:<44} {}", keys.join(", "), cmd.help(), cmd.name());
    }
}

fn run_terminal_check() -> Result<()> {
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

//! myTree: a keyboard-driven console file manager.
//!
//! `mytree [dir]` opens the file manager. `--check` shows the phase 0
//! terminal check screen, `--log <dir>` logs a tree headless and `--keys`
//! prints the key bindings.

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

const USAGE: &str = "usage: mytree [dir]
       mytree --init-config   write a starter config file
       mytree --config-path   show where the config file lives
       mytree --keys          list key bindings
       mytree --log <dir>     read a folder tree and print totals
       mytree --check         terminal check screen
       mytree --version";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => run_file_manager(PathBuf::from(".")),
        [flag] if flag == "--check" => run_terminal_check(),
        [flag] if flag == "--version" || flag == "-V" => {
            println!("mytree {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [flag] if flag == "--config-path" => {
            match mytree::config::path() {
                Some(p) => println!("{}", p.display()),
                None => println!("no config location on this system"),
            }
            Ok(())
        }
        [flag] if flag == "--init-config" => {
            let path = mytree::config::path()
                .ok_or_else(|| anyhow::anyhow!("no config location on this system"))?;
            mytree::config::init(&path)?;
            println!("wrote {}", path.display());
            Ok(())
        }
        [flag, dir] if flag == "--log" => log_headless(PathBuf::from(dir)),
        [flag] if flag == "--keys" => {
            print_keys();
            Ok(())
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        [dir] if !dir.starts_with('-') => run_file_manager(PathBuf::from(dir)),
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

    // Show the bindings in effect, including remaps from the config file.
    let km = mytree::config::load(mytree::config::path().as_deref()).keymap;
    for &cmd in Command::ALL {
        let keys: Vec<String> = km.keys_for(cmd).iter().map(ToString::to_string).collect();
        println!("{:<16} {:<44} {}", keys.join(", "), cmd.help(), cmd.name());
    }
}

/// Run a full-screen loop: set up the terminal, run `body`, always restore.
fn with_terminal(body: impl FnOnce(&mut ratatui::DefaultTerminal) -> Result<()>) -> Result<()> {
    // ratatui::init enters the alternate screen, enables raw mode and installs
    // a panic hook that restores the terminal before printing the panic.
    let mut terminal = ratatui::init();
    execute!(stdout(), EnableMouseCapture)?;
    let result = body(&mut terminal);
    let _ = execute!(stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

fn run_file_manager(start: PathBuf) -> Result<()> {
    use mytree::tui::{self, App as Fm, Control as FmControl};
    use mytree::vfs::LocalFs;

    // Open before entering the alternate screen so errors print normally.
    let mut app = Fm::new(Arc::new(LocalFs), &start)
        .map_err(|e| anyhow::anyhow!("can't open {}: {e}", start.display()))?;
    app.apply_config(mytree::config::load(mytree::config::path().as_deref()));
    with_terminal(|terminal| {
        let mut dirty = true;
        loop {
            if dirty {
                terminal.draw(|frame| tui::draw(frame, &mut app))?;
            }
            // Wake often while a job runs so its progress keeps moving.
            let wait = if app.job.is_some() {
                Duration::from_millis(50)
            } else {
                Duration::from_millis(500)
            };
            dirty = false;
            if event::poll(wait)? {
                if app.handle_event(&event::read()?) == FmControl::Quit {
                    return Ok(());
                }
                dirty = true;
            }
            dirty |= app.tick();
        }
    })
}

fn run_terminal_check() -> Result<()> {
    with_terminal(run)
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

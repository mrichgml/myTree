# myTree

A keyboard-driven console file manager for Windows, macOS and Linux, in the
tree-and-file-list style of classic DOS file managers, with modern explorer
features. Built in Rust with [ratatui](https://ratatui.rs) on the crossterm
backend.

## Status

**Phase 0: terminal check.** The current binary opens a full-screen window
that shows terminal facts, a live log of key/mouse/resize/paste events, colour
swatches and a wide-character alignment test. It exists to confirm that
drawing and input behave the same across terminals before real features land.

See the [project plan](https://claude.ai/artifact/X7wEuXXTBCXbWWCxniG3jE) for
the architecture, feature milestones and phases.

## Build and run

Install Rust from <https://rustup.rs>, then:

```sh
cargo run            # debug build
cargo run --release  # optimised build
cargo test           # unit and render tests (no terminal needed)
```

Quit with `q`, `Esc` or `Ctrl+C`.

## Phase 0 terminal checklist

Run the binary in each terminal and check:

- [ ] Rounded borders draw as continuous lines
- [ ] Keys, including F-keys and Ctrl/Alt/Shift combos, appear once per press
- [ ] Mouse clicks and scrolling are logged with sensible coordinates
- [ ] Resizing the window redraws without garbage and updates the size
- [ ] The bars in "Wide characters" line up (emoji ZWJ sequences may not; note which)
- [ ] The second colour row is a smooth red-to-blue gradient (true colour)

Terminals: Windows Terminal, legacy conhost (cmd.exe), VS Code terminal,
macOS Terminal, iTerm2, GNOME Terminal, tmux.

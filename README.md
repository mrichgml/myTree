# myTree

A keyboard-driven console file manager for Windows, macOS and Linux, in the
tree-and-file-list style of classic DOS file managers, with modern explorer
features. Built in Rust with [ratatui](https://ratatui.rs) on the crossterm
backend.

## Status

**Phase 1: core model.** The tree model, local-disk VFS, sorting,
filespecs, tagging, key bindings and command dispatch are in place and tested
headless. The interactive screen is still the phase 0 terminal check; the
real tree and file list UI arrives in phase 2.

```sh
mytree               # phase 0 terminal check screen
mytree --log <dir>   # read every directory under <dir> and print totals
mytree --keys        # list the default key bindings
```

See the [project plan](https://claude.ai/artifact/X7wEuXXTBCXbWWCxniG3jE) for
the architecture, feature milestones and phases.

## Layout

| Path | What |
| --- | --- |
| `src/vfs/` | Filesystem trait and local-disk backend (drives, hidden files, symlinks, junctions) |
| `src/core/tree.rs` | Lazy directory tree, branch logging with progress and cancel |
| `src/core/nav.rs` | Cursor, focus and command dispatch for tree and file list |
| `src/core/sort.rs` | Natural, case-insensitive sorting by name, extension, size, date |
| `src/core/filespec.rs` | Wildcard filespecs such as `*.rs;*.toml` |
| `src/core/tags.rs` | Tags kept as full paths, so they work across directories |
| `src/command.rs` | Every user action as a named command |
| `src/keymap.rs` | Key chord parsing and default bindings |
| `src/app.rs`, `src/ui.rs` | Phase 0 terminal check screen |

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

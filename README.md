# myTree

A keyboard-driven console file manager for Windows, macOS and Linux, in the
tree-and-file-list style of classic DOS file managers, with modern explorer
features. Built in Rust with [ratatui](https://ratatui.rs) on the crossterm
backend.

## Status

**Phase 3: file operations.** Browse with a directory tree on the left and
the file list on the right, tag files across directories, and copy, move,
rename, create folders and delete to the Recycle Bin / Trash. Copies and moves
run in the background with a progress bar; `Esc` cancels, and a cancelled
copy never leaves a half-written file behind. If a file already exists you
choose overwrite, skip, overwrite all, skip all or cancel.

```sh
mytree [dir]         # open the file manager (current directory by default)
mytree --check       # phase 0 terminal check screen
mytree --log <dir>   # read every directory under <dir> and print totals
mytree --keys        # list the default key bindings
```

Main keys: arrows or `hjkl` to move and expand, `Tab` switch pane, `Space`
tag, `a`/`u`/`i` tag all, untag all, invert, `Ctrl+t` tag by filespec, `f`
filter, `b` branch view, `g` go to path, `s` sort, `*` log every directory
below, `.` hidden files, `[`/`]` resize panes, `?` all keys, `q` quit. The
mouse wheel scrolls and clicks select.

File operations act on the item under the cursor (a file in the file list, or
a folder in the tree): `c` copy, `m` move, `r` rename, `d` delete, `n` new
folder, `o` open with the default app. With Ctrl they act on every tagged
file: `Ctrl+c` copy, `Ctrl+x` move, `Ctrl+d` delete.

See the [project plan](https://claude.ai/artifact/X7wEuXXTBCXbWWCxniG3jE) for
the architecture, feature milestones and phases.

## Layout

| Path | What |
| --- | --- |
| `src/vfs/` | Filesystem trait and local-disk backend (drives, hidden files, symlinks, junctions) |
| `src/core/tree.rs` | Lazy directory tree, branch logging with progress and cancel |
| `src/ops/` | Background copy/move/delete jobs, rename, new folder, open |
| `src/core/nav.rs` | Cursor, focus and command dispatch for tree and file list |
| `src/core/sort.rs` | Natural, case-insensitive sorting by name, extension, size, date |
| `src/core/filespec.rs` | Wildcard filespecs such as `*.rs;*.toml` |
| `src/core/tags.rs` | Tags kept as full paths, so they work across directories |
| `src/command.rs` | Every user action as a named command |
| `src/keymap.rs` | Key chord parsing and default bindings |
| `src/tui/` | The interactive screen: input handling, rendering, formatting |
| `src/app.rs`, `src/ui.rs` | Phase 0 terminal check screen (`--check`) |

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

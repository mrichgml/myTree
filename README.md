# myTree

A keyboard-driven console file manager for Windows, macOS and Linux, in the
tree-and-file-list style of classic DOS file managers, with modern explorer
features. Built in Rust with [ratatui](https://ratatui.rs) on the crossterm
backend.

## Status

**Phase 5.** The default screen is two side-by-side file panels. Each panel
lists `..`, then folders, then files. `Enter` opens a folder or a file,
`Backspace` goes up, and `Tab` switches the active panel. Copy and move
prefill the other panel's folder. `F9` or `w` switches to the tree-and-file-list
view (directory tree on the left, files on the right) and back. Tag files
across directories, and copy, move, rename, create folders and delete to the
Recycle Bin / Trash. Copies and moves run in the background with a progress
bar; `Esc` cancels, and a cancelled copy never leaves a half-written file
behind. A config file provides key remapping, colour themes and the starting
layout; fuzzy find and a text / hex file viewer are also available.

```sh
mytree [dir]           # open the file manager (current directory by default)
mytree --init-config   # write a starter config file
mytree --config-path   # show where the config file lives
mytree --keys          # list key bindings (including your remaps)
mytree --log <dir>     # read every directory under <dir> and print totals
mytree --check         # terminal check screen
mytree --version
```

Main keys: arrows or `hjkl` to move, `Enter` to open a folder or file,
`Backspace` to go up, `Tab` to switch panel (or pane in the tree view),
`F9` or `w` to switch between two panels and the tree view, `Space` tag,
`a`/`u`/`i` tag all, untag all, invert, `Ctrl+t` tag by filespec, `f`
filter, `b` branch view, `g` go to path, `/` fuzzy find, `v` or `F3` view the
file, `s` sort, `*` log every directory below, `.` hidden files, `[`/`]`
resize the tree pane, `?` all keys, `q` quit. The mouse wheel scrolls and
clicks select; in the two-panel view a click on the other panel makes it
active.

File operations act on the item under the cursor (a file or folder in a
panel or the file list, or a folder in the tree): `c` copy, `m` move, `r`
rename, `d` delete, `n` new folder, `o` open with the default app. With Ctrl
they act on every tagged file: `Ctrl+c` copy, `Ctrl+x` move, `Ctrl+d` delete.
The `..` row cannot be tagged or used as an operation target. Set
`layout = "tree"` in the config file to start in the tree view.

**Fuzzy find** (`/`) searches every folder and file the tree has read so far
(press `*` first to read a whole branch). Type to narrow, arrows to pick,
`Enter` to jump there.

**Viewer** (`v`/`F3`) shows text files with scrolling; binary files show as a
hex dump. `Esc` or `q` closes it.

## Configuration

The config file is `%APPDATA%\mytree\config.toml` on Windows and
`~/.config/mytree/config.toml` elsewhere (`$XDG_CONFIG_HOME` is honoured).
Run `mytree --init-config` to create a commented starter file:

```toml
[general]
show_hidden = false   # show dotfiles and hidden files
split = 40            # tree pane width in percent (15-85)
sort = "name"         # name | extension | size | date
theme = "dark"        # dark | light
layout = "panels"     # panels (two side by side) | tree

[keys]                # "key" = "command"; "none" removes a binding
"Ctrl+q" = "quit"
"F3" = "preview"

[colors]              # names (red, light-blue, ...) or "#rrggbb"
accent = "#4ec9b0"    # slots: accent, tagged, cursor-fg, error, warning, link, special
```

Mistakes in the file never stop myTree from starting; they show as a warning
in the status bar.

## Releases

Pushing a tag such as `v0.1.0` runs `.github/workflows/release.yml`, which
builds Windows, macOS and Linux binaries and attaches them to a GitHub
release.

See the [project plan](https://claude.ai/artifact/X7wEuXXTBCXbWWCxniG3jE) for
the architecture, feature milestones and phases.

## Layout

| Path | What |
| --- | --- |
| `src/vfs/` | Filesystem trait and local-disk backend (drives, hidden files, symlinks, junctions) |
| `src/core/tree.rs` | Lazy directory tree, branch logging with progress and cancel |
| `src/ops/` | Background copy/move/delete jobs, rename, new folder, open |
| `src/core/nav.rs` | Cursor, focus and command dispatch for tree, file list and panels |
| `src/core/sort.rs` | Natural, case-insensitive sorting by name, extension, size, date |
| `src/core/filespec.rs` | Wildcard filespecs such as `*.rs;*.toml` |
| `src/core/tags.rs` | Tags kept as full paths, so they work across directories |
| `src/command.rs` | Every user action as a named command |
| `src/keymap.rs` | Key chord parsing and default bindings |
| `src/config.rs`, `src/theme.rs` | TOML config file, key remaps, colour themes |
| `src/tui/` | The interactive screen: input handling, rendering, fuzzy find, viewer |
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

//! Named commands. Every user action is a command, so key remapping, the
//! help screen and a future command palette all work from one list.

use std::fmt;
use std::str::FromStr;

macro_rules! commands {
    ($( $variant:ident => $name:literal, $help:literal; )*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Command { $( $variant, )* }

        impl Command {
            pub const ALL: &'static [Command] = &[ $( Command::$variant, )* ];

            /// Stable kebab-case name used in config files.
            pub fn name(self) -> &'static str {
                match self { $( Command::$variant => $name, )* }
            }

            /// One-line description for the help screen.
            pub fn help(self) -> &'static str {
                match self { $( Command::$variant => $help, )* }
            }
        }
    };
}

commands! {
    Quit => "quit", "Quit";
    CursorUp => "cursor-up", "Move up";
    CursorDown => "cursor-down", "Move down";
    PageUp => "page-up", "Move up one page";
    PageDown => "page-down", "Move down one page";
    CursorTop => "cursor-top", "Go to first item";
    CursorBottom => "cursor-bottom", "Go to last item";
    Expand => "expand", "Expand directory, or move to its first child";
    Collapse => "collapse", "Collapse directory, or move to its parent";
    ToggleExpand => "toggle-expand", "Expand or collapse directory";
    LogBranch => "log-branch", "Read every directory under the cursor";
    ToggleHidden => "toggle-hidden", "Show or hide hidden files";
    SwitchPane => "switch-pane", "Switch to the other pane or panel";
    TogglePanels => "toggle-panels", "Switch between two panels and the tree view";
    SplitNarrower => "split-narrower", "Make the tree pane narrower";
    SplitWider => "split-wider", "Make the tree pane wider";
    ToggleTag => "toggle-tag", "Tag or untag the current file";
    TagAll => "tag-all", "Tag all files in the list";
    UntagAll => "untag-all", "Untag all files in the list";
    InvertTags => "invert-tags", "Invert tags in the list";
    TagBySpec => "tag-by-spec", "Tag files matching a filespec";
    Filter => "filter", "Filter the file list by filespec";
    BranchView => "branch-view", "Show all files under the current directory";
    GoToPath => "go-to-path", "Jump to a path";
    FuzzyFind => "fuzzy-find", "Fuzzy find in the tree";
    Preview => "preview", "View the current file";
    CycleSort => "cycle-sort", "Change sort order";
    Copy => "copy", "Copy current file";
    Move => "move", "Move current file";
    Rename => "rename", "Rename current file";
    Delete => "delete", "Move current file to the trash";
    MakeDir => "make-dir", "Create a directory";
    CopyTagged => "copy-tagged", "Copy tagged files";
    MoveTagged => "move-tagged", "Move tagged files";
    DeleteTagged => "delete-tagged", "Move tagged files to the trash";
    Open => "open", "Open with the default app";
    Refresh => "refresh", "Re-read the current directory";
    Help => "help", "Show key bindings";
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Command {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Command::ALL
            .iter()
            .copied()
            .find(|c| c.name() == s)
            .ok_or_else(|| format!("unknown command {s:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn names_round_trip_and_are_unique() {
        let mut seen = HashSet::new();
        for &c in Command::ALL {
            assert!(seen.insert(c.name()), "duplicate name {}", c.name());
            assert_eq!(c.name().parse::<Command>(), Ok(c));
            assert!(!c.help().is_empty());
        }
        assert!("no-such-thing".parse::<Command>().is_err());
    }
}

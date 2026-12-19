//! The uncommitted changes of a workspace's folder: which files differ, and how.

use std::sync::Arc;

use alacritty_terminal::vte::ansi::Rgb;

use crate::preview::{Line, MUTED_COLOR, PLAIN, colored};
use crate::terminal::frame::Style;

/// More files than anyone reads in a list; the rest are counted, not shown.
pub const MAX_FILES: usize = 2000;
/// A diff longer than this is cut, so a generated file cannot stall the panel.
const MAX_DIFF_LINES: usize = 20_000;
/// New files diffed along with the tracked ones when all changes are shown.
pub const MAX_NEW_IN_ALL: usize = 20;

const ADDED: Rgb = Rgb { r: 0x98, g: 0xc3, b: 0x79 };
const REMOVED: Rgb = Rgb { r: 0xe0, g: 0x6c, b: 0x75 };
const MODIFIED: Rgb = Rgb { r: 0xe5, g: 0xc0, b: 0x7b };
const MOVED: Rgb = Rgb { r: 0x56, g: 0xb6, b: 0xc2 };
const ADDED_BACKGROUND: Rgb = Rgb { r: 0x2a, g: 0x37, b: 0x2c };
const REMOVED_BACKGROUND: Rgb = Rgb { r: 0x3c, g: 0x2a, b: 0x2e };
const SELECTED_BACKGROUND: Rgb = Rgb { r: 0x2f, g: 0x46, b: 0x59 };
const HEADER: Style = Style { color: Rgb { r: 0xd7, g: 0xda, b: 0xe0 }, bold: true, italic: false, dim: false };

/// One changed path, as the workspace's folder sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Git's two letters: the index's state, then the working tree's.
    pub code: [char; 2],
    /// Relative to the workspace's folder, so git and the file system both find it from there.
    pub path: String,
    /// A rename's or copy's source.
    pub from: Option<String>,
}

impl Change {
    pub fn untracked(&self) -> bool {
        self.code == ['?', '?']
    }

    pub fn color(&self) -> Rgb {
        let letters = [self.code[0], self.code[1]];
        if letters.contains(&'D') {
            REMOVED
        } else if letters.contains(&'R') || letters.contains(&'C') {
            MOVED
        } else if letters.contains(&'A') || self.untracked() {
            ADDED
        } else {
            MODIFIED
        }
    }

    /// What the list shows for this change: one letter for what happened, then the path.
    pub fn letter(&self) -> char {
        match self.code {
            ['?', '?'] => 'U',
            [index, ' ' | '.'] => index,
            [_, tree] => tree,
        }
    }
}

/// The changes of the folder, from `git status --porcelain=v1 -z -- .` and the folder's place in
/// the repository, from `git rev-parse --show-prefix`. Git names paths from the repository's top.
pub fn parse_status(output: &str, prefix: &str) -> Vec<Change> {
    let relative = |path: &str| path.strip_prefix(prefix).unwrap_or(path).to_owned();
    let mut entries = output.split('\0').filter(|entry| !entry.is_empty());
    let mut changes = Vec::new();
    while let Some(entry) = entries.next() {
        let mut letters = entry.chars();
        let (Some(index), Some(tree)) = (letters.next(), letters.next()) else { continue };
        let Some(path) = entry.get(3..) else { continue };
        // A rename or copy names its source next.
        let from = matches!(index, 'R' | 'C').then(|| entries.next().map(relative)).flatten();
        changes.push(Change { code: [index, tree], path: relative(path), from });
    }
    changes
}

/// The folder's changes as the panel holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    /// Up to [`MAX_FILES`] of them.
    pub changes: Vec<Change>,
    pub total: usize,
}

impl ChangeSet {
    pub fn new(mut changes: Vec<Change>) -> Self {
        let total = changes.len();
        changes.truncate(MAX_FILES);
        Self { changes, total }
    }

    pub fn find(&self, path: &str) -> Option<&Change> {
        self.changes.iter().find(|change| change.path == path)
    }
}

/// The list in the panel: all changes first, then every file, with the chosen one marked.
pub fn list_lines(changes: &[Change], selected: Option<&str>, total: usize) -> Arc<Vec<Line>> {
    let mark = |line: &mut Line, chosen: bool| {
        if chosen {
            line.background = Some(SELECTED_BACKGROUND);
        }
    };
    let mut all = Line::default();
    all.push("All changes", HEADER);
    all.push(format!("  {total}"), colored(MUTED_COLOR));
    mark(&mut all, selected.is_none());
    let mut lines = vec![all];
    for change in changes {
        let mut line = Line::default();
        line.push(format!(" {} ", change.letter()), colored(change.color()));
        if let Some(from) = &change.from {
            line.push(format!("{from} → "), colored(MUTED_COLOR));
        }
        line.push(change.path.as_str(), PLAIN);
        mark(&mut line, selected == Some(change.path.as_str()));
        lines.push(line);
    }
    if total > changes.len() {
        lines.push(Line::plain(&format!("  and {} more", total - changes.len()), colored(MUTED_COLOR)));
    }
    Arc::new(lines)
}

/// Colors a unified diff: added and removed lines on tinted rows, hunks and file headers apart.
pub fn diff_lines(diff: &str) -> Arc<Vec<Line>> {
    let mut lines: Vec<Line> = diff
        .lines()
        .take(MAX_DIFF_LINES)
        .map(|text| {
            let header = ["diff ", "index ", "--- ", "+++ ", "new file", "deleted file", "similarity", "rename ", "old mode", "new mode", "Binary"];
            if header.iter().any(|start| text.starts_with(start)) {
                let style = if text.starts_with("diff ") { HEADER } else { colored(MUTED_COLOR) };
                Line::plain(text, style)
            } else if text.starts_with("@@") {
                Line::plain(text, colored(MOVED))
            } else if text.starts_with('+') {
                Line { background: Some(ADDED_BACKGROUND), ..Line::plain(text, colored(ADDED)) }
            } else if text.starts_with('-') {
                Line { background: Some(REMOVED_BACKGROUND), ..Line::plain(text, colored(REMOVED)) }
            } else {
                Line::plain(text, PLAIN)
            }
        })
        .collect();
    if diff.lines().nth(MAX_DIFF_LINES).is_some() {
        lines.push(Line::plain(&format!("… cut after {MAX_DIFF_LINES} lines"), colored(MUTED_COLOR)));
    }
    if lines.is_empty() {
        lines.push(Line::plain("No changes.", colored(MUTED_COLOR)));
    }
    Arc::new(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_changes_relative_to_the_folder() {
        let output = " M sub/a.rs\0A  sub/new.rs\0R  sub/b.rs\0sub/old.rs\0?? sub/x y.txt\0";
        let changes = parse_status(output, "sub/");
        let paths: Vec<&str> = changes.iter().map(|change| change.path.as_str()).collect();
        assert_eq!(paths, ["a.rs", "new.rs", "b.rs", "x y.txt"]);
        assert_eq!(changes[2].from.as_deref(), Some("old.rs"));
        assert!(changes[3].untracked());
        assert_eq!(changes[0].letter(), 'M');
        assert_eq!(changes[3].letter(), 'U');
    }

    #[test]
    fn the_list_marks_the_chosen_file() {
        let changes = parse_status(" M a\0 M b\0", "");
        let lines = list_lines(&changes, Some("b"), 2);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].background.is_none() && lines[2].background.is_some());
        assert!(list_lines(&changes, None, 2)[0].background.is_some());
    }

    #[test]
    fn colors_added_and_removed_lines() {
        let lines = diff_lines("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n same\n");
        assert_eq!(lines[1].background, None, "the --- header is not a removal");
        assert_eq!(lines[4].background, Some(REMOVED_BACKGROUND));
        assert_eq!(lines[5].background, Some(ADDED_BACKGROUND));
        assert_eq!(lines[6].background, None);
    }
}

//! The uncommitted changes of a workspace's folder: which files differ, and how.

use std::sync::Arc;

use crate::look::Shade;
use crate::preview::{Ink, Line, ListRow, MUTED_COLOR, PLAIN, RowMark, colored};

/// More files than anyone reads in a list; the rest are counted, not shown.
pub const MAX_FILES: usize = 2000;
/// A diff longer than this is cut, so a generated file cannot stall the panel.
const MAX_DIFF_LINES: usize = 20_000;
/// New files diffed along with the tracked ones when all changes are shown.
pub const MAX_NEW_IN_ALL: usize = 20;

const ADDED: Shade = Shade::new(0x98c379, 0x98c379, 0x2b722e);
const REMOVED: Shade = Shade::new(0xe06c75, 0xe06c75, 0xb3303a);
const MODIFIED: Shade = Shade::new(0xe5c07b, 0xe5c07b, 0x855800);
const MOVED: Shade = Shade::new(0x56b6c2, 0x56b6c2, 0x0b6d7a);
const ADDED_BACKGROUND: Shade = Shade::new(0x1f3227, 0x2b3d35, 0xdff3e0);
const REMOVED_BACKGROUND: Shade = Shade::new(0x3a2528, 0x453036, 0xfbe2e3);
const HEADER: Ink = Ink { color: Shade::new(0xd7dae0, 0xe6e9ef, 0x16191e), bold: true, italic: false, dim: false };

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

    pub fn color(&self) -> Shade {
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
pub fn list_rows(changes: &[Change], selected: Option<&str>, total: usize) -> Arc<Vec<ListRow>> {
    let mut all = Line::default();
    all.push("All changes", HEADER);
    all.push(format!("  {total}"), colored(MUTED_COLOR));
    let mut rows = vec![ListRow { depth: 0, mark: RowMark::None, line: all, selected: selected.is_none() }];
    for change in changes {
        let mut line = Line::default();
        if let Some(from) = &change.from {
            line.push(format!("{from} → "), colored(MUTED_COLOR));
        }
        line.push(change.path.as_str(), PLAIN);
        let mark = RowMark::Letter(change.letter(), change.color());
        rows.push(ListRow { depth: 0, mark, line, selected: selected == Some(change.path.as_str()) });
    }
    if total > changes.len() {
        let line = Line::plain(&format!("and {} more", total - changes.len()), colored(MUTED_COLOR));
        rows.push(ListRow { depth: 0, mark: RowMark::Blank, line, selected: false });
    }
    Arc::new(rows)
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
        let rows = list_rows(&changes, Some("b"), 2);
        assert_eq!(rows.len(), 3);
        assert!(!rows[0].selected && rows[2].selected);
        assert!(list_rows(&changes, None, 2)[0].selected);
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

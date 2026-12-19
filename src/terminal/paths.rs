//! Finds a file path under a grid position, as compilers and grep print them: `src/main.rs`,
//! `./notes.md`, `~/log.txt`, `/etc/hosts`, with an optional `:line` or `:line:column`.

use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point};
use alacritty_terminal::term::cell::Flags;

/// A path as printed, and the line it points at, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintedPath {
    pub path: String,
    pub line: Option<usize>,
}

fn separates(character: char) -> bool {
    character.is_whitespace() || character.is_control() || "<>\"'`()[]{},;|│┃".contains(character)
}

/// The path in `token`, with a line number after it if there is one.
fn parse(token: &str) -> Option<PrintedPath> {
    let token = token.trim_end_matches(['.', ':']);
    if token.contains("://") {
        return None;
    }
    let mut parts = token.split(':');
    let path = parts.next()?;
    let line = parts.next().and_then(|line| line.parse().ok());
    // A word alone is not taken for a path: it needs a folder or an extension.
    let named = path.contains('/') || path.rsplit_once('.').is_some_and(|(stem, extension)| !stem.is_empty() && !extension.is_empty());
    let plain = path.chars().all(|c| c.is_alphanumeric() || "/._-~+@".contains(c));
    (named && plain && !path.is_empty()).then(|| PrintedPath { path: path.to_owned(), line })
}

/// The path printed around `point`, on its row.
pub fn path_at<T>(term: &Term<T>, point: Point) -> Option<PrintedPath> {
    let grid = term.grid();
    let row = &grid[point.line];
    let text: Vec<char> = (0..grid.columns())
        .map(|column| &row[Column(column)])
        .map(|cell| if cell.flags.contains(Flags::WIDE_CHAR_SPACER) { ' ' } else { cell.c })
        .collect();
    let at = point.column.0;
    if separates(*text.get(at)?) {
        return None;
    }
    let start = text[..at].iter().rposition(|&c| separates(c)).map_or(0, |found| found + 1);
    let end = text[at..].iter().position(|&c| separates(c)).map_or(text.len(), |found| at + found);
    parse(&text[start..end].iter().collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(token: &str) -> Option<(String, Option<usize>)> {
        parse(token).map(|found| (found.path, found.line))
    }

    #[test]
    fn reads_paths_as_tools_print_them() {
        assert_eq!(path("src/main.rs:42:7"), Some(("src/main.rs".into(), Some(42))));
        assert_eq!(path("./notes.md"), Some(("./notes.md".into(), None)));
        assert_eq!(path("~/log.txt:3:"), Some(("~/log.txt".into(), Some(3))));
        assert_eq!(path("/etc/hosts."), Some(("/etc/hosts".into(), None)));
        assert_eq!(path("Cargo.toml"), Some(("Cargo.toml".into(), None)));
    }

    #[test]
    fn leaves_words_and_links_alone() {
        assert_eq!(path("hello"), None);
        assert_eq!(path("https://example.com/a.html"), None);
        assert_eq!(path(".bashrc"), None, "a dotfile needs a folder: ./.bashrc");
        assert_eq!(path("a$(b)/c"), None);
    }
}

//! Finds what Ctrl+click opens under a grid position: a web link, or the path of a file.

use std::fmt;
use std::ops::Range;

use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;

use super::paths::{self, PrintedPath};

/// Rows searched in each direction for the rest of a wrapped URL or path.
const MAX_WRAPPED_ROWS: i32 = 16;

/// The cells `start..end` of one grid line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub line: Line,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Address(String),
    File(PrintedPath),
}

impl fmt::Display for Target {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(uri) => formatter.write_str(uri),
            Self::File(PrintedPath { path, line: Some(line) }) => write!(formatter, "{path}:{line}"),
            Self::File(PrintedPath { path, line: None }) => formatter.write_str(path),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub target: Target,
    pub segments: Vec<Segment>,
}

/// The link at `point`. Paths are links only where their `files` can be opened, which those of a
/// server cannot.
pub fn link_at<T>(term: &Term<T>, point: Point, files: bool) -> Option<Link> {
    if let Some(link) = hyperlink_at(term, point) {
        return Some(link).filter(|link| files || matches!(link.target, Target::Address(_)));
    }
    let text = Wrapped::around(term, point);
    let index = text.index?;
    if let Some(range) = find_url(&text.characters, index) {
        return Some(Link { target: Target::Address(text.characters[range.clone()].iter().collect()), segments: text.segments(range) });
    }
    let (range, path) = paths::find(&text.characters, index).filter(|_| files)?;
    Some(Link { target: Target::File(path), segments: text.segments(range) })
}

/// A link a program declared with OSC 8.
fn hyperlink_at<T>(term: &Term<T>, point: Point) -> Option<Link> {
    let grid = term.grid();
    let row = &grid[point.line];
    let target = row[point.column].hyperlink()?;
    let same = |column: usize| row[Column(column)].hyperlink().as_ref() == Some(&target);

    let mut start = point.column.0;
    while start > 0 && same(start - 1) {
        start -= 1;
    }
    let mut end = point.column.0 + 1;
    while end < grid.columns() && same(end) {
        end += 1;
    }
    let segments = vec![Segment { line: point.line, start, end }];
    let uri = target.uri();
    let target = paths::from_uri(uri).map_or_else(|| Target::Address(uri.to_owned()), Target::File);
    Some(Link { target, segments })
}

/// A line as a program printed it, which may go on over several rows.
struct Wrapped {
    characters: Vec<char>,
    /// Where each character is.
    cells: Vec<(Line, usize)>,
    /// The character at the point asked about.
    index: Option<usize>,
}

impl Wrapped {
    fn around<T>(term: &Term<T>, point: Point) -> Self {
        let grid = term.grid();
        let columns = grid.columns();
        let last = Column(columns - 1);
        let wraps = |line: Line| grid[line][last].flags.contains(Flags::WRAPLINE);

        let mut first = point.line;
        while first > grid.topmost_line() && point.line - first < MAX_WRAPPED_ROWS && wraps(first - 1) {
            first -= 1;
        }
        let mut final_line = point.line;
        while final_line < grid.bottommost_line()
            && final_line - point.line < MAX_WRAPPED_ROWS
            && wraps(final_line)
        {
            final_line += 1;
        }

        let mut text = Self { characters: Vec::new(), cells: Vec::new(), index: None };
        for line in first.0..=final_line.0 {
            let line = Line(line);
            for column in 0..columns {
                let cell = &grid[line][Column(column)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                if point.line == line && point.column.0 == column {
                    text.index = Some(text.characters.len());
                }
                text.characters.push(cell.c);
                text.cells.push((line, column));
            }
        }
        text
    }

    fn segments(&self, range: Range<usize>) -> Vec<Segment> {
        let mut segments: Vec<Segment> = Vec::new();
        for &(line, column) in &self.cells[range] {
            match segments.last_mut() {
                Some(segment) if segment.line == line => segment.end = column + 1,
                _ => segments.push(Segment { line, start: column, end: column + 1 }),
            }
        }
        segments
    }
}

fn ends_token(character: char) -> bool {
    character.is_whitespace()
        || character.is_control()
        || matches!(character, '<' | '>' | '"' | '`' | '\0' | '│' | '┃')
}

fn starts_with(text: &[char], prefix: &str) -> bool {
    let mut characters = text.iter();
    prefix.chars().all(|expected| characters.next() == Some(&expected))
}

/// The range of the `http(s)` URL covering `index`, if any.
fn find_url(text: &[char], index: usize) -> Option<Range<usize>> {
    if ends_token(*text.get(index)?) {
        return None;
    }
    let token_start = text[..index].iter().rposition(|&c| ends_token(c)).map_or(0, |at| at + 1);
    let token_end = text[index..].iter().position(|&c| ends_token(c)).map_or(text.len(), |at| index + at);

    let start = (token_start..=index).find(|&at| {
        starts_with(&text[at..token_end], "http://") || starts_with(&text[at..token_end], "https://")
    })?;
    let end = trim_url_end(&text[start..token_end]) + start;
    (index < end).then_some(start..end)
}

/// Drops punctuation that belongs to the sentence rather than the URL.
fn trim_url_end(url: &[char]) -> usize {
    let mut end = url.len();
    while let Some(&last) = url[..end].last() {
        let unmatched = |open: char, close: char| {
            let count = |wanted: char| url[..end].iter().filter(|&&c| c == wanted).count();
            last == close && count(close) > count(open)
        };
        let closes_nothing = unmatched('(', ')') || unmatched('[', ']');
        if closes_nothing || matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'') {
            end -= 1;
        } else {
            break;
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str, index: usize) -> Option<String> {
        let characters: Vec<char> = text.chars().collect();
        find_url(&characters, index).map(|range| characters[range].iter().collect())
    }

    #[test]
    fn stops_at_whitespace() {
        assert_eq!(url("go https://a.b/c now", 5).as_deref(), Some("https://a.b/c"));
        assert_eq!(url("go https://a.b/c now", 18), None);
    }

    #[test]
    fn leaves_sentence_punctuation_out() {
        assert_eq!(url("https://a.b/c.", 3).as_deref(), Some("https://a.b/c"));
        assert_eq!(url("(https://a.b/c)", 3).as_deref(), Some("https://a.b/c"));
    }

    #[test]
    fn keeps_balanced_brackets() {
        assert_eq!(url("https://a.b/c_(d)", 3).as_deref(), Some("https://a.b/c_(d)"));
    }

    #[test]
    fn ignores_other_schemes() {
        assert_eq!(url("file:///etc/passwd", 3), None);
        assert_eq!(url("javascript:alert(1)", 3), None);
    }

    #[test]
    fn the_pointer_must_be_on_the_url() {
        assert_eq!(url("x=https://a.b", 0), None);
    }
}

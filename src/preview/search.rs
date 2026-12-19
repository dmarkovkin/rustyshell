//! Finds text in a preview.

use super::Line;

/// More matches than anyone steps through, and a bound on the work per keystroke.
pub const MAX_MATCHES: usize = 100_000;

/// A found range, in characters of one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    pub start: usize,
    pub length: usize,
}

fn folded(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

/// What a search looks for: the query, ignoring case.
pub fn needle(query: &str) -> Vec<char> {
    query.chars().map(folded).collect()
}

/// Adds the occurrences in one line. Returns false once the results are full.
pub fn find_in_line(content: &Line, line: usize, needle: &[char], matches: &mut Vec<Match>) -> bool {
    if needle.is_empty() {
        return true;
    }
    let text: Vec<char> = content.pieces.iter().flat_map(|piece| piece.text.chars()).map(folded).collect();
    let mut start = 0;
    while start + needle.len() <= text.len() {
        if text[start..start + needle.len()] == needle[..] {
            matches.push(Match { line, start, length: needle.len() });
            if matches.len() == MAX_MATCHES {
                return false;
            }
            start += needle.len();
        } else {
            start += 1;
        }
    }
    true
}

/// Finds every occurrence, ignoring case.
pub fn find(lines: &[Line], query: &str) -> Vec<Match> {
    let needle = needle(query);
    let mut matches = Vec::new();
    for (line, content) in lines.iter().enumerate() {
        if !find_in_line(content, line, &needle, &mut matches) {
            break;
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::{MUTED_COLOR, PLAIN, colored};

    fn line(text: &str) -> Line {
        Line::plain(text, PLAIN)
    }

    #[test]
    fn finds_every_occurrence_ignoring_case() {
        let found = find(&[line("Foo foo"), line("bar"), line("FOO")], "foo");
        let places: Vec<(usize, usize)> = found.iter().map(|item| (item.line, item.start)).collect();
        assert_eq!(places, [(0, 0), (0, 4), (2, 0)]);
    }

    #[test]
    fn finds_cyrillic_ignoring_case() {
        assert_eq!(find(&[line("ПРИВЕТ мир")], "привет").len(), 1);
    }

    #[test]
    fn a_match_can_cross_styles() {
        let mut styled = Line::default();
        styled.push("ab", PLAIN);
        styled.push("cd", colored(MUTED_COLOR));
        assert_eq!(find(&[styled], "bc"), [Match { line: 0, start: 1, length: 2 }]);
    }

    #[test]
    fn an_empty_query_finds_nothing() {
        assert_eq!(find(&[line("abc")], ""), []);
    }

    #[test]
    fn overlaps_count_once() {
        assert_eq!(find(&[line("aaaa")], "aa").len(), 2);
    }
}

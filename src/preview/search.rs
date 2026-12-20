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
pub struct Needle {
    folded: Vec<char>,
    /// The same as bytes, when the query is ASCII: most text is as well, and is then searched
    /// without decoding it.
    ascii: Option<Vec<u8>>,
}

/// Where `wanted`, which is lowercase and not empty, first stands in `text`, ignoring case.
fn position(text: &[u8], wanted: &[u8]) -> Option<usize> {
    text.windows(wanted.len()).position(|window| window[0].to_ascii_lowercase() == wanted[0] && window.eq_ignore_ascii_case(wanted))
}

impl Needle {
    pub fn new(query: &str) -> Self {
        let folded: Vec<char> = query.chars().map(folded).collect();
        let ascii = folded.iter().map(|character| u8::try_from(*character).ok().filter(u8::is_ascii)).collect();
        Self { folded, ascii }
    }

    pub fn is_empty(&self) -> bool {
        self.folded.is_empty()
    }

    /// Whether a line read from a file surely holds no match, told without making a [`Line`] of
    /// it. That replaces some characters, so only a line it leaves as it is can be told.
    pub fn is_absent(&self, bytes: &[u8]) -> bool {
        let Some(wanted) = self.ascii.as_ref().filter(|wanted| !wanted.is_empty()) else { return false };
        let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
        // A tab becomes spaces, which only a query with a space can find.
        let tabs = !wanted.contains(&b' ');
        // Without a way out, the check takes many bytes at a time.
        let kept = bytes.iter().fold(true, |kept, &byte| kept & (matches!(byte, b' '..=b'~') | (tabs & (byte == b'\t'))));
        kept && position(bytes, wanted).is_none()
    }

    /// Adds the occurrences in one line. Returns false once the results are full.
    pub fn find_in_line(&self, content: &Line, line: usize, matches: &mut Vec<Match>) -> bool {
        if self.is_empty() {
            return true;
        }
        if content.pieces.iter().all(|piece| piece.text.is_ascii()) {
            // ASCII text holds nothing else.
            let Some(wanted) = &self.ascii else { return true };
            let joined: String;
            let text = match content.pieces.as_slice() {
                [only] => only.text.as_bytes(),
                pieces => {
                    joined = pieces.iter().map(|piece| piece.text.as_str()).collect();
                    joined.as_bytes()
                }
            };
            return add_all(line, wanted.len(), matches, |from| Some(from + position(&text[from..], wanted)?));
        }
        let text: Vec<char> = content.pieces.iter().flat_map(|piece| piece.text.chars()).map(folded).collect();
        let wanted = &self.folded;
        add_all(line, wanted.len(), matches, |from| {
            Some(from + text[from..].windows(wanted.len()).position(|window| window == wanted.as_slice())?)
        })
    }
}

/// Adds each occurrence that `next` finds from a place on. Returns false once the results are full.
fn add_all(line: usize, length: usize, matches: &mut Vec<Match>, next: impl Fn(usize) -> Option<usize>) -> bool {
    let mut from = 0;
    while let Some(start) = next(from) {
        matches.push(Match { line, start, length });
        if matches.len() == MAX_MATCHES {
            return false;
        }
        from = start + length;
    }
    true
}

/// Finds every occurrence, ignoring case.
pub fn find(lines: &[Line], query: &str) -> Vec<Match> {
    let needle = Needle::new(query);
    let mut matches = Vec::new();
    for (line, content) in lines.iter().enumerate() {
        if !needle.find_in_line(content, line, &mut matches) {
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
    fn ascii_and_other_text_find_each_other_s_letters() {
        // The Kelvin sign's lowercase is the letter k.
        assert_eq!(find(&[line("300 \u{212a}")], "k").len(), 1);
        assert_eq!(find(&[line("ok")], "\u{212a}").len(), 1);
        assert_eq!(find(&[line("plain"), line("мир plain")], "PLAIN").len(), 2);
        assert_eq!(find(&[line("plain")], "мир"), []);
    }

    #[test]
    fn a_raw_line_is_skipped_only_when_its_shown_text_has_no_match() {
        let raw = ["one two", "ONE", "a\tb", "a\rb", "ab\r", "a\u{1}b", "мир one", "", "tab\tone"];
        for text in raw {
            for query in ["one", "a b", "a  ", "ab", "b", "\u{b7}", "a", "two\r", "мир", "zz"] {
                let shown = !find(&[line(text)], query).is_empty();
                assert!(!(shown && Needle::new(query).is_absent(text.as_bytes())), "{query:?} in {text:?}");
            }
        }
        assert!(Needle::new("zz").is_absent(b"tab\tone\r"), "the usual line is told at once");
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

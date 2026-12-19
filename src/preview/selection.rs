//! Text selected with the mouse in a preview, as in the terminal: a drag selects characters, a
//! double click words and a triple click lines.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::Event;
use iced::advanced::mouse::click;
use iced::keyboard;
use unicode_width::UnicodeWidthChar;

use super::Line;
use super::lines::characters;
use crate::terminal::input::{KeyPress, copies_elsewhere};

/// A place between two characters of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub line: usize,
    pub character: usize,
}

/// The end of a line, however long it is.
const LINE_END: usize = usize::MAX;

/// From a place up to another, which is not before it.
pub type Range = (Place, Place);

/// What a drag selects by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Character,
    Word,
    Line,
}

impl From<click::Kind> for Unit {
    fn from(kind: click::Kind) -> Self {
        match kind {
            click::Kind::Single => Self::Character,
            click::Kind::Double => Self::Word,
            click::Kind::Triple => Self::Line,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    unit: Unit,
    /// What the press selected; a drag grows the selection from it in either direction.
    anchor: Range,
    range: Range,
}

/// The part of one line that is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selected {
    pub start: usize,
    /// May lie past the line's end.
    pub stop: usize,
    /// The selection goes on to the next line, so the line break is selected as well.
    pub continues: bool,
}

impl Selection {
    pub fn start(unit: Unit, at: Range) -> Self {
        Self { unit, anchor: at, range: at }
    }

    pub fn unit(&self) -> Unit {
        self.unit
    }

    /// Grows the selection to include `to`, but no further than `reach` lines from where it began.
    pub fn extend(&mut self, to: Range, reach: usize) {
        let (mut start, mut end) = (self.anchor.0.min(to.0), self.anchor.1.max(to.1));
        let first = self.anchor.0.line.saturating_sub(reach);
        let last = self.anchor.1.line.saturating_add(reach);
        if start.line < first {
            start = Place { line: first, character: 0 };
        }
        if end.line > last {
            end = Place { line: last, character: LINE_END };
        }
        self.range = (start, end);
    }

    /// A click without a drag selects nothing.
    pub fn is_empty(&self) -> bool {
        self.range.0 == self.range.1
    }

    /// The first and the last line with selected text.
    pub fn lines(&self) -> (usize, usize) {
        (self.range.0.line, self.range.1.line)
    }

    pub fn on_line(&self, line: usize) -> Option<Selected> {
        let (start, end) = self.range;
        (start.line..=end.line).contains(&line).then_some(Selected {
            start: if line == start.line { start.character } else { 0 },
            stop: if line == end.line { end.character } else { LINE_END },
            continues: line < end.line,
        })
    }

    /// The selected text of `lines`, the first of which is line `first`.
    pub fn text(&self, lines: &[Line], first: usize) -> String {
        let mut text = String::new();
        for (index, line) in lines.iter().enumerate() {
            let Some(selected) = self.on_line(first + index) else { continue };
            text.extend(characters(line).skip(selected.start).take(selected.stop.saturating_sub(selected.start)));
            if selected.continues {
                text.push('\n');
            }
        }
        text
    }
}

/// Finds `x`, in cells, in a row that shows the characters `from..to` of a line: the place
/// between characters nearest to it, and the character under it.
fn locate(line: &Line, from: usize, to: Option<usize>, x: f32) -> (usize, usize) {
    let count = to.map_or(usize::MAX, |to| to.saturating_sub(from));
    let mut column = 0.0;
    let mut index = from;
    for character in characters(line).skip(from).take(count) {
        let cells = character.width().unwrap_or(0) as f32;
        if x < column + cells {
            let nearest = if x < column + cells / 2.0 { index } else { index + 1 };
            return (nearest, index);
        }
        column += cells;
        index += 1;
    }
    (index, index)
}

#[derive(PartialEq, Eq)]
enum Class {
    Word,
    Space,
    Other,
}

fn class(character: char) -> Class {
    if character.is_alphanumeric() || character == '_' {
        Class::Word
    } else if character.is_whitespace() {
        Class::Space
    } else {
        Class::Other
    }
}

/// The word, the run of spaces or the single sign at `index`.
fn word_around(line: &Line, index: usize) -> (usize, usize) {
    let text: Vec<char> = characters(line).collect();
    let Some(&under) = text.get(index) else { return (text.len(), text.len()) };
    let kind = class(under);
    if kind == Class::Other {
        return (index, index + 1);
    }
    let start = text[..index].iter().rposition(|&character| class(character) != kind).map_or(0, |at| at + 1);
    let end = text[index..].iter().position(|&character| class(character) != kind).map_or(text.len(), |at| index + at);
    (start, end)
}

/// What a press or a drag at `x`, in cells, selects in a row that shows the characters
/// `from..to` of line `number`.
pub fn range_at(unit: Unit, line: &Line, number: usize, from: usize, to: Option<usize>, x: f32) -> Range {
    let (nearest, under) = locate(line, from, to, x);
    let (start, end) = match unit {
        Unit::Character => (nearest, nearest),
        Unit::Word => word_around(line, under),
        Unit::Line => (0, LINE_END),
    };
    (Place { line: number, character: start }, Place { line: number, character: end })
}

/// Whether a key press asks a preview to copy: Ctrl+C, or the keys that copy in the terminal.
pub fn copies(event: &Event) -> bool {
    let Event::Keyboard(keyboard::Event::KeyPressed { key, physical_key, modifiers, text, .. }) = event else {
        return false;
    };
    copies_elsewhere(&KeyPress { key, physical: *physical_key, modifiers: *modifiers, text: text.as_deref() })
}

/// Whether the preview on screen holds a selection, which the terminal reads to leave the copy
/// keys to it. Each view makes a new one, so a preview that is gone holds nothing.
#[derive(Debug, Clone, Default)]
pub struct Held(Arc<AtomicBool>);

impl Held {
    pub fn set(&self, held: bool) {
        self.0.store(held, Ordering::Relaxed);
    }

    pub fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PLAIN;

    fn line(text: &str) -> Line {
        Line::plain(text, PLAIN)
    }

    fn place(line: usize, character: usize) -> Place {
        Place { line, character }
    }

    /// Presses at `from` and drags to `to`, each a line and a column, in lines shown whole.
    fn dragged(lines: &[Line], unit: Unit, from: (usize, f32), to: (usize, f32)) -> Selection {
        let at = |(number, x): (usize, f32)| range_at(unit, &lines[number], number, 0, None, x);
        let mut selection = Selection::start(unit, at(from));
        selection.extend(at(to), usize::MAX);
        selection
    }

    #[test]
    fn a_drag_selects_from_the_nearest_gaps() {
        let lines = [line("hello world")];
        let selection = dragged(&lines, Unit::Character, (0, 0.2), (0, 4.7));
        assert_eq!(selection.text(&lines, 0), "hello");
    }

    #[test]
    fn a_drag_backwards_selects_the_same() {
        let lines = [line("hello world")];
        let selection = dragged(&lines, Unit::Character, (0, 4.7), (0, 0.2));
        assert_eq!(selection.text(&lines, 0), "hello");
    }

    #[test]
    fn a_click_selects_nothing() {
        let lines = [line("hello")];
        assert!(dragged(&lines, Unit::Character, (0, 2.2), (0, 2.4)).is_empty());
    }

    #[test]
    fn lines_are_joined_by_line_breaks() {
        let lines = [line("one"), line(""), line("three")];
        let selection = dragged(&lines, Unit::Character, (0, 1.0), (2, 2.0));
        assert_eq!(selection.text(&lines, 0), "ne\n\nth");
    }

    #[test]
    fn a_double_click_selects_a_word() {
        let lines = [line("let snake_case = 1;")];
        let selection = dragged(&lines, Unit::Word, (0, 6.5), (0, 6.5));
        assert_eq!(selection.text(&lines, 0), "snake_case");
    }

    #[test]
    fn a_double_click_on_a_sign_selects_only_it() {
        let lines = [line("a == b")];
        let selection = dragged(&lines, Unit::Word, (0, 2.5), (0, 2.5));
        assert_eq!(selection.text(&lines, 0), "=");
    }

    #[test]
    fn a_drag_after_a_double_click_selects_whole_words() {
        let lines = [line("one two three")];
        let selection = dragged(&lines, Unit::Word, (0, 5.0), (0, 9.0));
        assert_eq!(selection.text(&lines, 0), "two three");
        let selection = dragged(&lines, Unit::Word, (0, 5.0), (0, 1.0));
        assert_eq!(selection.text(&lines, 0), "one two");
    }

    #[test]
    fn a_triple_click_selects_the_line_without_its_break() {
        let lines = [line("one"), line("two")];
        let selection = dragged(&lines, Unit::Line, (1, 1.0), (1, 1.0));
        assert_eq!(selection.text(&lines, 0), "two");
    }

    #[test]
    fn wide_characters_take_two_cells() {
        let lines = [line("漢字ab")];
        let selection = dragged(&lines, Unit::Character, (0, 2.2), (0, 4.9));
        assert_eq!(selection.text(&lines, 0), "字a");
    }

    #[test]
    fn a_wrapped_row_counts_from_its_first_character() {
        let wrapped = line("abcdefgh");
        assert_eq!(range_at(Unit::Character, &wrapped, 3, 4, None, 1.1).0, place(3, 5));
        // Past the end of a row that wraps, the place is where the next row begins.
        assert_eq!(range_at(Unit::Character, &wrapped, 3, 0, Some(4), 9.0).0, place(3, 4));
    }

    #[test]
    fn a_selection_reaches_no_further_than_allowed() {
        let mut selection = Selection::start(Unit::Character, (place(100, 3), place(100, 3)));
        selection.extend((place(500, 1), place(500, 1)), 10);
        assert_eq!(selection.lines(), (100, 110));
        selection.extend((place(0, 1), place(0, 1)), 10);
        assert_eq!(selection.lines(), (90, 100));
        assert_eq!(selection.on_line(90).map(|selected| selected.start), Some(0));
    }

    #[test]
    fn text_is_taken_from_lines_that_start_later() {
        let lines = [line("seven"), line("eight")];
        let mut selection = Selection::start(Unit::Character, (place(7, 2), place(7, 2)));
        selection.extend((place(8, 2), place(8, 2)), usize::MAX);
        assert_eq!(selection.text(&lines, 7), "ven\nei");
    }
}

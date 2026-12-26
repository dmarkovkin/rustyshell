//! Read-only previews of the files in a workspace.
//!
//! Files may come from anyone, so nothing here runs or fetches anything they mention.

mod highlight;
pub mod large;
pub mod large_view;
pub mod lines;
pub mod load;
mod markdown;
pub mod search;
pub mod selection;
pub mod tree;

use crate::look::Shade;
use crate::terminal::frame::Style;

/// How a piece of text looks, whatever the look of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ink {
    pub color: Shade,
    pub bold: bool,
    pub italic: bool,
    pub dim: bool,
}

impl From<Ink> for Style {
    fn from(ink: Ink) -> Self {
        Self { color: ink.color.rgb(), bold: ink.bold, italic: ink.italic, dim: ink.dim }
    }
}

/// A piece of text in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub style: Ink,
}

/// One logical line of a preview.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    pub pieces: Vec<Piece>,
    pub background: Option<Shade>,
}

impl Line {
    pub fn push(&mut self, text: impl Into<String>, style: Ink) {
        let text = clean(&text.into());
        match self.pieces.last_mut() {
            Some(last) if last.style == style => last.text.push_str(&text),
            _ if text.is_empty() => {}
            _ => self.pieces.push(Piece { text, style }),
        }
    }

    pub fn plain(text: &str, style: Ink) -> Self {
        let mut line = Self::default();
        line.push(text, style);
        line
    }
}

/// What stands before a row of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowMark {
    None,
    /// Leaves the room a mark takes, so names line up.
    Blank,
    Folder { open: bool },
    /// What happened to a changed file.
    Letter(char, Shade),
}

/// One row of a list: the file tree or the changed files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    /// How many folders of the list it lies in.
    pub depth: usize,
    pub mark: RowMark,
    pub line: Line,
    pub selected: bool,
}

const TAB: &str = "    ";

/// Characters that reorder the text around them, which can make code read as something it is not.
fn reorders(character: char) -> bool {
    matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Replaces what could not be drawn, or would mislead: tabs become spaces, and control
/// characters and those that reorder text a dot.
fn clean(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\t' => output.push_str(TAB),
            '\r' => {}
            character if character.is_control() || reorders(character) => output.push('·'),
            character => output.push(character),
        }
    }
    output
}

pub const TEXT_COLOR: Shade = crate::look::INK;
/// The names of folders in a tree.
pub const FOLDER_COLOR: Shade = Shade::new(0x61afef, 0x61afef, 0x1f5fbf);
pub const MUTED_COLOR: Shade = Shade::new(0x888f9c, 0x969dab, 0x5f6773);

pub const fn colored(color: Shade) -> Ink {
    Ink { color, bold: false, italic: false, dim: false }
}

pub const PLAIN: Ink = colored(TEXT_COLOR);

//! Reduces the visible grid to a few draw commands.
//!
//! Text is grouped into runs of equal style, so a screen costs a few hundred
//! draw calls rather than one per cell.

use alacritty_terminal::term::RenderableContent;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

use super::palette::{ColorScheme, resolve, resolve_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub color: Rgb,
    pub bold: bool,
    pub italic: bool,
    pub dim: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRun {
    pub row: usize,
    pub column: usize,
    /// Width of the text in cells.
    pub cells: usize,
    /// A wide character stands alone, as its glyph need not match two cells exactly.
    pub wide: bool,
    pub text: String,
    pub style: Style,
}

/// A horizontal range of cells in one row.
#[derive(Debug, PartialEq, Eq)]
pub struct Span {
    pub row: usize,
    pub column: usize,
    pub cells: usize,
    pub color: Rgb,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cursor {
    pub row: usize,
    pub column: usize,
    pub shape: CursorShape,
    pub color: Rgb,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub backgrounds: Vec<Span>,
    pub underlines: Vec<Span>,
    pub strikeouts: Vec<Span>,
    pub runs: Vec<TextRun>,
    pub cursor: Option<Cursor>,
}

impl Frame {
    pub fn build(content: RenderableContent<'_>, palette: ColorScheme) -> Self {
        let offset = content.display_offset as i32;
        let colors = content.colors;
        let default_background = resolve(Color::Named(NamedColor::Background), colors, palette);
        let cursor_point = content.cursor.point;
        let cursor_visible = content.cursor.shape != CursorShape::Hidden;
        let cursor_color = resolve(Color::Named(NamedColor::Cursor), colors, palette);
        let block_cursor = cursor_visible && content.cursor.shape == CursorShape::Block;
        let selection = content.selection;

        let mut frame = Frame::default();
        for indexed in content.display_iter {
            let cell = indexed.cell;
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let Ok(row) = usize::try_from(indexed.point.line.0 + offset) else { continue };
            let column = indexed.point.column.0;
            let cells = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };

            let (mut foreground, mut background) =
                (resolve_text(cell.fg, cell.flags.contains(Flags::BOLD), colors, palette), resolve(cell.bg, colors, palette));
            let selected = selection.is_some_and(|range| range.contains(indexed.point));
            if cell.flags.contains(Flags::INVERSE) != selected {
                std::mem::swap(&mut foreground, &mut background);
            }
            let under_cursor = block_cursor && indexed.point == cursor_point;
            if under_cursor {
                foreground = background;
                background = cursor_color;
            }

            if background != default_background {
                extend_span(&mut frame.backgrounds, row, column, cells, background);
            }
            if cell.flags.intersects(Flags::ALL_UNDERLINES) {
                extend_span(&mut frame.underlines, row, column, cells, foreground);
            }
            if cell.flags.contains(Flags::STRIKEOUT) {
                extend_span(&mut frame.strikeouts, row, column, cells, foreground);
            }
            if !cell.flags.contains(Flags::HIDDEN) {
                let style = Style {
                    color: foreground,
                    bold: cell.flags.contains(Flags::BOLD),
                    italic: cell.flags.contains(Flags::ITALIC),
                    dim: cell.flags.contains(Flags::DIM),
                };
                push_text(&mut frame.runs, row, column, cell, style, under_cursor);
            }
        }

        for run in &mut frame.runs {
            let trimmed = run.text.trim_end_matches(' ').len();
            run.cells -= run.text.len() - trimmed;
            run.text.truncate(trimmed);
        }
        frame.runs.retain(|run| !run.text.is_empty());

        if cursor_visible
            && let Ok(row) = usize::try_from(cursor_point.line.0 + offset)
        {
            frame.cursor = Some(Cursor {
                row,
                column: cursor_point.column.0,
                shape: content.cursor.shape,
                color: cursor_color,
            });
        }
        frame
    }
}

fn extend_span(spans: &mut Vec<Span>, row: usize, column: usize, cells: usize, color: Rgb) {
    if let Some(last) = spans.last_mut()
        && last.row == row
        && last.color == color
        && last.column + last.cells == column
    {
        last.cells += cells;
        return;
    }
    spans.push(Span { row, column, cells, color });
}

fn push_text(
    runs: &mut Vec<TextRun>,
    row: usize,
    column: usize,
    cell: &Cell,
    style: Style,
    isolated: bool,
) {
    // The grid keeps tabs for copying, but they have no glyph.
    let character = if cell.c == '\t' { ' ' } else { cell.c };
    let wide = cell.flags.contains(Flags::WIDE_CHAR);
    if let Some(last) = runs.last_mut()
        && !isolated
        && !wide
        && !last.wide
        && last.row == row
        && last.column + last.cells == column
        && (last.style == style || character == ' ')
    {
        last.text.push(character);
        last.text.extend(cell.zerowidth().into_iter().flatten());
        last.cells += 1;
        return;
    }
    if character == ' ' && cell.zerowidth().is_none() {
        return;
    }
    let mut text = String::from(character);
    text.extend(cell.zerowidth().into_iter().flatten());
    let cells = if wide { 2 } else { 1 };
    runs.push(TextRun { row, column, cells, wide, text, style });
}

//! A scrolling view of styled lines, drawn by the terminal's rasterizer.
//!
//! Only visible rows cost anything, so a file with many lines scrolls like a short one.

use std::cell::RefCell;
use std::sync::Arc;

use iced::advanced::Renderer as _;
use iced::advanced::clipboard::Kind as Clipboards;
use iced::advanced::mouse::Click;
use iced::advanced::{Clipboard, Shell};
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::mouse::{self, Button, ScrollDelta};
use alacritty_terminal::vte::ansi::Rgb;
use iced::{Color, Element, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme};
use unicode_width::UnicodeWidthChar;

use super::search::Match;
use super::selection::{self, Held, Range, Selection, Unit};
use super::{Line, Piece};
use crate::terminal::frame::{Frame, Span, TextRun};
use crate::terminal::raster::{Rasterizer, draw_rows};
use crate::terminal::view::cell_size;

pub const PADDING: f32 = 4.0;
pub const WHEEL_LINES: f32 = 3.0;
pub const SCROLLBAR: Color = Color::from_rgb8(0x58, 0x5b, 0x70);
const MATCH_BACKGROUND: Rgb = Rgb { r: 0x3e, g: 0x44, b: 0x51 };
const CURRENT_BACKGROUND: Rgb = Rgb { r: 0x8a, g: 0x5a, b: 0x2b };
const SELECTION_BACKGROUND: Rgb = Rgb { r: 0x2f, g: 0x46, b: 0x59 };
pub const SCROLLBAR_WIDTH: f32 = 3.0;
pub const MIN_THUMB: f32 = 16.0;

/// Where a screen row starts: a logical line and a character inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualRow {
    line: usize,
    start: usize,
}

impl VisualRow {
    /// A whole line on one row.
    pub fn whole(line: usize) -> Self {
        Self { line, start: 0 }
    }
}

pub(super) fn characters(line: &Line) -> impl Iterator<Item = char> + '_ {
    line.pieces.iter().flat_map(|piece| piece.text.chars())
}

/// Breaks a line to fit `columns`, at a space when one is close enough.
fn wrap_line(line: &Line, index: usize, columns: usize, rows: &mut Vec<VisualRow>) {
    let text: Vec<char> = characters(line).collect();
    let mut start = 0;
    let mut width = 0;
    let mut last_space = None;
    rows.push(VisualRow { line: index, start: 0 });
    for (at, &character) in text.iter().enumerate() {
        let cells = character.width().unwrap_or(0);
        if width + cells > columns {
            let next = last_space.filter(|&space| space > start).map_or(at, |space| space + 1);
            rows.push(VisualRow { line: index, start: next });
            width = text[next..at].iter().map(|c| c.width().unwrap_or(0)).sum();
            start = next;
            last_space = None;
        }
        if character == ' ' {
            last_space = Some(at);
        }
        width += cells;
    }
}

pub fn visual_rows(lines: &[Line], columns: usize, wrap: bool) -> Vec<VisualRow> {
    let mut rows = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        if wrap {
            wrap_line(line, index, columns.max(1), &mut rows);
        } else {
            rows.push(VisualRow { line: index, start: 0 });
        }
    }
    rows
}

/// Adds the text of `piece` at `column`, up to `limit` cells.
fn add_piece(piece: &Piece, row: usize, column: &mut usize, limit: usize, frame: &mut Frame) {
    let mut run: Option<TextRun> = None;
    for character in piece.text.chars() {
        let cells = character.width().unwrap_or(0);
        if *column + cells > limit {
            break;
        }
        if cells == 2 {
            frame.runs.extend(run.take());
            let text = character.to_string();
            frame.runs.push(TextRun { row, column: *column, cells, wide: true, text, style: piece.style });
        } else {
            let current = run.get_or_insert_with(|| TextRun {
                row,
                column: *column,
                cells: 0,
                wide: false,
                text: String::new(),
                style: piece.style,
            });
            current.text.push(character);
            current.cells += cells;
        }
        *column += cells;
    }
    frame.runs.extend(run);
}

/// Search results to mark in the text.
#[derive(Clone, Copy, Default)]
pub struct Marks<'a> {
    pub matches: &'a [Match],
    pub current: Option<usize>,
}

/// The cell where the character at `index` of a line starts, counting from `from`.
fn column_of(line: &Line, from: usize, index: usize) -> usize {
    characters(line).skip(from).take(index.saturating_sub(from)).map(|c| c.width().unwrap_or(0)).sum()
}

/// The first cell and the number of cells that the characters `start..stop` of a line take on
/// a screen row, which ends before the character `end` when the line goes on below.
fn cells_of(line: &Line, visual: VisualRow, end: Option<usize>, start: usize, stop: usize) -> Option<(usize, usize)> {
    let start = start.max(visual.start);
    let stop = stop.min(end.unwrap_or(usize::MAX));
    (start < stop).then(|| (column_of(line, visual.start, start), column_of(line, start, stop)))
}

/// Where the row at `index` ends, if its line goes on in the next row.
fn row_end(rows: &[VisualRow], index: usize) -> Option<usize> {
    let line = rows.get(index)?.line;
    rows.get(index + 1).filter(|next| next.line == line).map(|next| next.start)
}

/// Paints the matches that fall on one screen row.
fn mark_row(frame: &mut Frame, line: &Line, visual: VisualRow, end: Option<usize>, row: usize, marks: Marks<'_>) {
    let first = marks.matches.partition_point(|item| item.line < visual.line);
    for (offset, item) in marks.matches[first..].iter().enumerate() {
        if item.line != visual.line {
            break;
        }
        let Some((column, cells)) = cells_of(line, visual, end, item.start, item.start + item.length) else { continue };
        let color = if marks.current == Some(first + offset) { CURRENT_BACKGROUND } else { MATCH_BACKGROUND };
        frame.backgrounds.push(Span { row, column, cells, color });
    }
}

/// The rows a frame was laid out from, as [`build_frame`] takes them.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub lines: &'a [Line],
    pub rows: &'a [VisualRow],
    pub first: usize,
    pub count: usize,
    pub columns: usize,
    /// The number of the first of `lines` in the file.
    pub base: usize,
}

/// Paints the selected text over a frame. A selected line break shows as one more cell.
pub fn select_rows(frame: &mut Frame, shown: Shown<'_>, selection: &Selection) {
    for (row, visual) in shown.rows.iter().skip(shown.first).take(shown.count).enumerate() {
        let Some(selected) = selection.on_line(shown.base + visual.line) else { continue };
        let line = &shown.lines[visual.line];
        let end = row_end(shown.rows, shown.first + row);
        let Some((column, cells)) = cells_of(line, *visual, end, selected.start, selected.stop) else { continue };
        let cells = cells + usize::from(selected.continues && end.is_none());
        let column = column.min(shown.columns);
        let cells = cells.min(shown.columns - column);
        if cells > 0 {
            frame.backgrounds.push(Span { row, column, cells, color: SELECTION_BACKGROUND });
        }
    }
}

/// Lays out the rows starting at `first`, as the rasterizer expects them.
pub fn build_frame(
    lines: &[Line],
    rows: &[VisualRow],
    first: usize,
    count: usize,
    columns: usize,
    marks: Marks<'_>,
) -> Frame {
    let mut frame = Frame::default();
    for (row, visual) in rows.iter().skip(first).take(count).enumerate() {
        let line = &lines[visual.line];
        // A wrapped row ends where the next one begins.
        let end = row_end(rows, first + row);
        let cells = end.map_or(usize::MAX, |end| end - visual.start);
        if let Some(color) = line.background {
            frame.backgrounds.push(Span { row, column: 0, cells: columns, color });
        }
        mark_row(&mut frame, line, *visual, end, row, marks);
        let mut column = 0;
        let mut skip = visual.start;
        let mut left = cells;
        for piece in &line.pieces {
            let taken = Piece {
                text: piece.text.chars().skip(skip).take(left).collect(),
                style: piece.style,
            };
            skip = skip.saturating_sub(piece.text.chars().count());
            left = left.saturating_sub(taken.text.chars().count());
            add_piece(&taken, row, &mut column, columns, &mut frame);
        }
    }
    frame
}

#[derive(Default)]
struct State {
    font_size: f32,
    font: Font,
    scale: f32,
    cell: Size,
    raster: RefCell<Option<Rasterizer>>,
    /// What the visual rows were built from. Holding it keeps the comparison honest.
    source: Option<(Arc<Vec<Line>>, usize)>,
    rows: Vec<VisualRow>,
    columns: usize,
    visible: usize,
    offset: usize,
    wheel: f32,
    /// The last line brought into view on request.
    revealed: Option<u64>,
    selection: Option<Selection>,
    /// The button is held after a press in the text.
    selecting: bool,
    click: Option<Click>,
}

pub struct LinesView<'a, Message> {
    lines: &'a Arc<Vec<Line>>,
    font_size: f32,
    font: Font,
    scale: f32,
    wrap: bool,
    on_click: Option<Box<dyn Fn(usize) -> Message + 'a>>,
    marks: Marks<'a>,
    /// A request to show a line, which a new token repeats.
    reveal: Option<(u64, usize)>,
    held: Held,
}

impl<'a, Message> LinesView<'a, Message> {
    pub fn new(lines: &'a Arc<Vec<Line>>, font_size: f32, font: Font, scale: f32) -> Self {
        Self { lines, font_size, font, scale, wrap: true, on_click: None, marks: Marks::default(), reveal: None, held: Held::default() }
    }

    /// Tells the terminal whether this view holds a selection, so the copy keys copy it here.
    pub fn holding(mut self, held: Held) -> Self {
        self.held = held;
        self
    }

    /// Marks search results and scrolls to `reveal` when its token changes.
    pub fn search(mut self, marks: Marks<'a>, reveal: Option<(u64, usize)>) -> Self {
        self.marks = marks;
        self.reveal = reveal;
        self
    }

    /// Keeps one line per row, cutting what does not fit.
    pub fn unwrapped(mut self) -> Self {
        self.wrap = false;
        self
    }

    /// Keeps one line per row and reports clicked lines.
    pub fn list(mut self, on_click: impl Fn(usize) -> Message + 'a) -> Self {
        self.wrap = false;
        self.on_click = Some(Box::new(on_click));
        self
    }
}

impl State {
    fn has_selection(&self) -> bool {
        self.selection.is_some_and(|selection| !selection.is_empty())
    }

    fn prepare(&mut self, lines: &Arc<Vec<Line>>, size: Size, wrap: bool) {
        self.columns = (((size.width - 2.0 * PADDING) / self.cell.width).floor() as usize).max(1);
        self.visible = (((size.height - 2.0 * PADDING) / self.cell.height).floor() as usize).max(1);
        let same_lines = self.source.as_ref().is_some_and(|(source, _)| Arc::ptr_eq(source, lines));
        let same_width = self.source.as_ref().is_some_and(|(_, columns)| *columns == self.columns);
        if !same_lines || !same_width {
            if !same_lines && wrap {
                self.offset = 0;
            }
            if !same_lines {
                self.selection = None;
                self.selecting = false;
            }
            self.rows = visual_rows(lines, self.columns, wrap);
            self.source = Some((lines.clone(), self.columns));
        }
        self.offset = self.offset.min(self.rows.len().saturating_sub(self.visible));
    }

    /// Scrolls so `line` sits near the top, if it is not already in view.
    fn show_line(&mut self, line: usize) {
        let row = self.rows.partition_point(|visual| visual.line < line);
        if row < self.offset || row >= self.offset + self.visible {
            let limit = self.rows.len().saturating_sub(self.visible);
            self.offset = row.saturating_sub(self.visible / 3).min(limit);
        }
    }

    fn scroll(&mut self, delta: ScrollDelta) -> bool {
        self.wheel += match delta {
            ScrollDelta::Lines { y, .. } => y * WHEEL_LINES,
            ScrollDelta::Pixels { y, .. } => y / self.cell.height,
        };
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        let limit = self.rows.len().saturating_sub(self.visible) as f32;
        let offset = (self.offset as f32 - whole).clamp(0.0, limit) as usize;
        let changed = offset != self.offset;
        self.offset = offset;
        changed
    }

    /// What a press or a drag at `position` selects. Outside the rows it is the nearest one's.
    fn range_at(&self, lines: &[Line], bounds: Rectangle, position: Point, unit: Unit) -> Option<Range> {
        let row = ((position.y - bounds.y - PADDING) / self.cell.height).floor().clamp(0.0, (self.visible - 1) as f32);
        let index = (self.offset + row as usize).min(self.rows.len().checked_sub(1)?);
        let visual = self.rows[index];
        let line = lines.get(visual.line)?;
        let x = ((position.x - bounds.x - PADDING) / self.cell.width).max(0.0);
        Some(selection::range_at(unit, line, visual.line, visual.start, row_end(&self.rows, index), x))
    }

    fn press(&mut self, lines: &[Line], bounds: Rectangle, position: Point) {
        let click = Click::new(position, Button::Left, self.click);
        self.click = Some(click);
        let unit = Unit::from(click.kind());
        self.selection = self.range_at(lines, bounds, position, unit).map(|range| Selection::start(unit, range));
        self.selecting = self.selection.is_some();
    }

    /// Follows the pointer, scrolling a row at a time while it is above or below the text.
    fn drag(&mut self, lines: &[Line], bounds: Rectangle, position: Point) {
        if position.y < bounds.y {
            self.offset = self.offset.saturating_sub(1);
        } else if position.y > bounds.y + bounds.height {
            self.offset = (self.offset + 1).min(self.rows.len().saturating_sub(self.visible));
        }
        let Some(unit) = self.selection.map(|selection| selection.unit()) else { return };
        if let (Some(range), Some(selection)) = (self.range_at(lines, bounds, position, unit), &mut self.selection) {
            selection.extend(range, usize::MAX);
        }
    }

    fn selected_text(&self, lines: &[Line]) -> Option<String> {
        let selection = self.selection.filter(|selection| !selection.is_empty())?;
        let (first, last) = selection.lines();
        let last = last.min(lines.len().checked_sub(1)?);
        Some(selection.text(lines.get(first..=last)?, first)).filter(|text| !text.is_empty())
    }
}

impl<Message> Widget<Message, Theme, Renderer> for LinesView<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &Limits) -> Node {
        let state = tree.state.downcast_mut::<State>();
        #[allow(clippy::float_cmp, reason = "a change detector, not arithmetic")]
        if state.font_size != self.font_size || state.font != self.font || state.scale != self.scale {
            state.font_size = self.font_size;
            state.font = self.font;
            state.scale = self.scale;
            state.cell = cell_size(self.font_size, self.font, self.scale);
            let to_pixels = |logical: f32| (logical * self.scale).round() as usize;
            *state.raster.borrow_mut() = Some(Rasterizer::new(
                self.font,
                self.font_size * self.scale,
                to_pixels(state.cell.width),
                to_pixels(state.cell.height),
            ));
            state.source = None;
        }
        let node = layout::atomic(limits, Length::Fill, Length::Fill);
        state.prepare(self.lines, node.size(), self.wrap);
        if let Some((token, line)) = self.reveal
            && state.revealed != Some(token)
        {
            state.revealed = Some(token);
            state.show_line(line);
        }
        self.held.set(state.has_selection());
        node
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let over = cursor.position_over(bounds);
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if over.is_some() => {
                if state.scroll(*delta) {
                    shell.request_redraw();
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let Some(position) = over else {
                    // A press elsewhere ends the selection, as it would start one there.
                    if state.selection.take().is_some() {
                        shell.request_redraw();
                    }
                    return;
                };
                if let Some(on_click) = &self.on_click {
                    let row = ((position.y - bounds.y - PADDING) / state.cell.height).floor().max(0.0) as usize;
                    if let Some(visual) = state.rows.get(state.offset + row) {
                        shell.publish(on_click(visual.line));
                        shell.capture_event();
                    }
                } else {
                    state.press(self.lines, bounds, position);
                    shell.request_redraw();
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.selecting => {
                if let Some(position) = cursor.position() {
                    state.drag(self.lines, bounds, position);
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) if state.selecting => {
                state.selecting = false;
                match state.selected_text(self.lines) {
                    Some(text) => clipboard.write(Clipboards::Primary, text),
                    None => state.selection = None,
                }
                shell.request_redraw();
            }
            // The terminal keeps the keyboard, but leaves these keys to a selection here, the newer
            // one, as a press in the terminal would have ended it.
            Event::Keyboard(_) if selection::copies(event) => {
                if let Some(text) = state.selected_text(self.lines) {
                    clipboard.write(Clipboards::Standard, text);
                }
            }
            _ => {}
        }
        self.held.set(state.has_selection());
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let mut frame = build_frame(self.lines, &state.rows, state.offset, state.visible, state.columns, self.marks);
        if let Some(selection) = &state.selection {
            let shown =
                Shown { lines: self.lines, rows: &state.rows, first: state.offset, count: state.visible, columns: state.columns, base: 0 };
            select_rows(&mut frame, shown, selection);
        }
        let origin = Point::new(bounds.x + PADDING, bounds.y + PADDING);
        let shown = state.visible.min(state.rows.len());
        if let Some(raster) = state.raster.borrow_mut().as_mut() {
            draw_rows(renderer, raster, &frame, origin, state.columns, shown, state.scale, bounds);
        }
        if state.rows.len() > state.visible {
            let total = state.rows.len() as f32;
            let height = (bounds.height * state.visible as f32 / total).max(MIN_THUMB);
            let range = (state.rows.len() - state.visible) as f32;
            let thumb = Rectangle {
                x: bounds.x + bounds.width - SCROLLBAR_WIDTH,
                y: bounds.y + (bounds.height - height) * state.offset as f32 / range,
                width: SCROLLBAR_WIDTH,
                height,
            };
            renderer.with_layer(bounds, |renderer| {
                renderer.fill_quad(Quad { bounds: thumb, ..Quad::default() }, SCROLLBAR);
            });
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if !cursor.is_over(layout.bounds()) {
            mouse::Interaction::default()
        } else if self.on_click.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::Text
        }
    }
}

impl<'a, Message: 'a> From<LinesView<'a, Message>> for Element<'a, Message> {
    fn from(view: LinesView<'a, Message>) -> Self {
        Element::new(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PLAIN;

    fn line(text: &str) -> Line {
        Line::plain(text, PLAIN)
    }

    fn texts(lines: &[Line], columns: usize) -> Vec<String> {
        let rows = visual_rows(lines, columns, true);
        let frame = build_frame(lines, &rows, 0, rows.len(), columns, Marks::default());
        (0..rows.len())
            .map(|row| {
                let runs = frame.runs.iter().filter(|run| run.row == row);
                runs.map(|run| run.text.as_str()).collect::<String>()
            })
            .collect()
    }

    fn spans(text: &str, columns: usize, found: &[Match], current: Option<usize>) -> Vec<(usize, usize, usize, Rgb)> {
        let lines = [line(text)];
        let rows = visual_rows(&lines, columns, true);
        let marks = Marks { matches: found, current };
        let frame = build_frame(&lines, &rows, 0, rows.len(), columns, marks);
        frame.backgrounds.iter().map(|span| (span.row, span.column, span.cells, span.color)).collect()
    }

    #[test]
    fn a_match_is_marked_at_its_columns() {
        let found = [Match { line: 0, start: 2, length: 3 }];
        assert_eq!(spans("abcdefg", 20, &found, None), [(0, 2, 3, MATCH_BACKGROUND)]);
    }

    #[test]
    fn the_current_match_stands_out() {
        let found = [Match { line: 0, start: 0, length: 1 }, Match { line: 0, start: 2, length: 1 }];
        let marked = spans("abc", 20, &found, Some(1));
        assert_eq!(marked[0].3, MATCH_BACKGROUND);
        assert_eq!(marked[1].3, CURRENT_BACKGROUND);
    }

    #[test]
    fn a_match_across_a_wrap_is_marked_on_both_rows() {
        let found = [Match { line: 0, start: 2, length: 4 }];
        let marked = spans("abcdefgh", 4, &found, None);
        assert_eq!(marked, [(0, 2, 2, MATCH_BACKGROUND), (1, 0, 2, MATCH_BACKGROUND)]);
    }

    #[test]
    fn wide_characters_shift_the_mark() {
        let found = [Match { line: 0, start: 1, length: 1 }];
        assert_eq!(spans("漢a", 20, &found, None), [(0, 2, 1, MATCH_BACKGROUND)]);
    }

    fn selected(lines: &[Line], columns: usize, from: (usize, usize), to: (usize, usize)) -> Vec<(usize, usize, usize)> {
        let place = |(line, character)| selection::Place { line, character };
        let mut selection = Selection::start(Unit::Character, (place(from), place(from)));
        selection.extend((place(to), place(to)), usize::MAX);
        let rows = visual_rows(lines, columns, true);
        let mut frame = Frame::default();
        select_rows(&mut frame, Shown { lines, rows: &rows, first: 0, count: rows.len(), columns, base: 0 }, &selection);
        frame.backgrounds.iter().map(|span| (span.row, span.column, span.cells)).collect()
    }

    /// Keeps what was written, to each clipboard apart.
    #[derive(Default)]
    struct Written {
        primary: Option<String>,
        standard: Option<String>,
    }

    impl Clipboard for Written {
        fn read(&self, _kind: Clipboards) -> Option<String> {
            None
        }

        fn write(&mut self, kind: Clipboards, contents: String) {
            match kind {
                Clipboards::Primary => self.primary = Some(contents),
                Clipboards::Standard => self.standard = Some(contents),
            }
        }
    }

    /// A view of two lines that takes events at points given in cells.
    struct Probe {
        lines: Arc<Vec<Line>>,
        tree: Tree,
        clipboard: Written,
    }

    impl Probe {
        fn new() -> Self {
            let lines = Arc::new(vec![line("hello world"), line("second")]);
            let tree = Tree::new(&LinesView::<()>::new(&lines, 13.0, Font::MONOSPACE, 1.0) as &dyn Widget<(), Theme, Renderer>);
            Self { lines, tree, clipboard: Written::default() }
        }

        fn send(&mut self, event: Event, column: f32, row: f32) {
            let mut view = LinesView::<()>::new(&self.lines, 13.0, Font::MONOSPACE, 1.0);
            let renderer = Renderer::new(Font::MONOSPACE, 13.0.into());
            let node = view.layout(&mut self.tree, &renderer, &Limits::new(Size::ZERO, Size::new(400.0, 200.0)));
            let cell = cell_size(13.0, Font::MONOSPACE, 1.0);
            let cursor = mouse::Cursor::Available(Point::new(PADDING + column * cell.width, PADDING + row * cell.height));
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            let bounds = node.bounds();
            view.update(&mut self.tree, &event, Layout::new(&node), cursor, &renderer, &mut self.clipboard, &mut shell, &bounds);
        }

        fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
            self.send(Event::Mouse(mouse::Event::ButtonPressed(Button::Left)), from.0, from.1);
            self.send(Event::Mouse(mouse::Event::CursorMoved { position: Point::ORIGIN }), to.0, to.1);
            self.send(Event::Mouse(mouse::Event::ButtonReleased(Button::Left)), to.0, to.1);
        }

        fn copy(&mut self) {
            use iced::keyboard::{self, Key, Location, Modifiers, key::{Code, Physical}};
            let key = Key::Character("C".into());
            let event = keyboard::Event::KeyPressed {
                modified_key: key.clone(),
                key,
                physical_key: Physical::Code(Code::KeyC),
                location: Location::Standard,
                modifiers: Modifiers::CTRL | Modifiers::SHIFT,
                text: None,
                repeat: false,
            };
            self.send(Event::Keyboard(event), 50.0, 50.0);
        }
    }

    #[test]
    fn a_drag_selects_and_the_shortcut_copies() {
        let mut shown = Probe::new();
        shown.drag((0.2, 0.5), (4.7, 0.5));
        assert_eq!(shown.clipboard.primary.as_deref(), Some("hello"));
        assert_eq!(shown.clipboard.standard, None);
        shown.copy();
        assert_eq!(shown.clipboard.standard.as_deref(), Some("hello"));
    }

    #[test]
    fn a_drag_over_lines_copies_them_with_a_line_break() {
        let mut shown = Probe::new();
        shown.drag((6.1, 0.5), (3.1, 1.5));
        assert_eq!(shown.clipboard.primary.as_deref(), Some("world\nsec"));
    }

    #[test]
    fn a_press_elsewhere_ends_the_selection() {
        let mut shown = Probe::new();
        shown.drag((0.2, 0.5), (4.7, 0.5));
        shown.send(Event::Mouse(mouse::Event::ButtonPressed(Button::Left)), 500.0, 0.5);
        shown.copy();
        assert_eq!(shown.clipboard.standard, None);
    }

    #[test]
    fn a_click_selects_nothing() {
        let mut shown = Probe::new();
        shown.drag((2.2, 0.5), (2.3, 0.5));
        shown.copy();
        assert_eq!((shown.clipboard.primary.take(), shown.clipboard.standard.take()), (None, None));
    }

    #[test]
    fn a_selection_is_painted_at_its_columns() {
        assert_eq!(selected(&[line("abcdefg")], 20, (0, 2), (0, 5)), [(0, 2, 3)]);
    }

    #[test]
    fn a_selected_line_break_takes_a_cell() {
        let lines = [line("abc"), line(""), line("def")];
        assert_eq!(selected(&lines, 20, (0, 1), (2, 2)), [(0, 1, 3), (1, 0, 1), (2, 0, 2)]);
    }

    #[test]
    fn a_selection_follows_a_wrapped_line() {
        assert_eq!(selected(&[line("abcdefgh"), line("ij")], 4, (0, 2), (1, 1)), [(0, 2, 2), (1, 0, 4), (2, 0, 1)]);
    }

    #[test]
    fn short_lines_stay_whole() {
        assert_eq!(texts(&[line("abc")], 10), ["abc"]);
    }

    #[test]
    fn long_lines_wrap_at_spaces() {
        assert_eq!(texts(&[line("hello big world")], 10), ["hello big ", "world"]);
    }

    #[test]
    fn words_longer_than_a_row_are_cut() {
        assert_eq!(texts(&[line("abcdefghij")], 4), ["abcd", "efgh", "ij"]);
    }

    #[test]
    fn wide_characters_count_two_cells() {
        assert_eq!(texts(&[line("漢字漢字")], 5), ["漢字", "漢字"]);
    }

    #[test]
    fn a_very_long_line_wraps_quickly() {
        let long = line(&"x".repeat(200_000));
        let started = std::time::Instant::now();
        let rows = visual_rows(std::slice::from_ref(&long), 80, true);
        assert_eq!(rows.len(), 2500);
        assert!(started.elapsed().as_secs() < 2);
    }

    #[test]
    fn a_list_keeps_one_row_per_line() {
        assert_eq!(visual_rows(&[line("abcdefghij")], 4, false).len(), 1);
    }

    #[test]
    fn rows_past_the_width_are_cut_in_a_list() {
        let lines = [line("abcdefghij")];
        let rows = visual_rows(&lines, 4, false);
        assert_eq!(build_frame(&lines, &rows, 0, 1, 4, Marks::default()).runs[0].text, "abcd");
    }

    #[test]
    fn scrolling_shows_later_rows() {
        let lines: Vec<Line> = (0..5).map(|index| line(&index.to_string())).collect();
        let rows = visual_rows(&lines, 10, true);
        let frame = build_frame(&lines, &rows, 3, 2, 10, Marks::default());
        assert_eq!(frame.runs[0].text, "3");
        assert_eq!(frame.runs[0].row, 0);
        assert_eq!(frame.runs.len(), 2);
    }

    #[test]
    fn styles_keep_their_columns_across_pieces() {
        let mut styled = Line::default();
        styled.push("ab", PLAIN);
        styled.push("cd", crate::preview::colored(crate::preview::MUTED_COLOR));
        let rows = visual_rows(std::slice::from_ref(&styled), 10, true);
        let frame = build_frame(std::slice::from_ref(&styled), &rows, 0, 1, 10, Marks::default());
        assert_eq!(frame.runs[1].column, 2);
    }

    #[test]
    fn a_wrapped_row_continues_in_the_right_piece() {
        let mut styled = Line::default();
        styled.push("abcd", PLAIN);
        styled.push("efgh", crate::preview::colored(crate::preview::MUTED_COLOR));
        assert_eq!(texts(std::slice::from_ref(&styled), 6), ["abcdef", "gh"]);
    }
}

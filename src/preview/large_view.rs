//! Shows a large text file: only the lines in view are read, when they come into view.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::Arc;

use iced::advanced::Renderer as _;
use iced::advanced::clipboard::Kind as Clipboards;
use iced::advanced::mouse::Click;
use iced::advanced::{Clipboard, Shell};
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::mouse::{self, Button, ScrollDelta};
use iced::{Element, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme};

use super::Line;
use super::large::LargeFile;
use super::lines::{MIN_THUMB, Marks, PADDING, SCROLLBAR, SCROLLBAR_WIDTH, Shown, TEXT_INSET, VisualRow, WHEEL_LINES, build_frame, select_rows};
use super::search::Match;
use super::selection::{self, Held, Range, Selection, Unit};
use crate::terminal::raster::{Rasterizer, draw_rows};
use crate::terminal::view::cell_size;

/// How far a selection reaches from where it began, as its lines are read at once to be copied.
const SELECTION_REACH: usize = 5_000;

/// The lines last read, so a redraw without scrolling reads nothing.
struct Window {
    file: usize,
    first: usize,
    count: usize,
    lines: Vec<Line>,
}

#[derive(Default)]
struct State {
    font_size: f32,
    font: Font,
    scale: f32,
    cell: Size,
    raster: RefCell<Option<Rasterizer>>,
    window: RefCell<Option<Window>>,
    columns: usize,
    visible: usize,
    offset: usize,
    wheel: f32,
    revealed: Option<u64>,
    /// The file the selection is in. Holding it keeps the comparison honest.
    selected_in: Option<Arc<LargeFile>>,
    selection: Option<Selection>,
    /// The button is held after a press in the text.
    selecting: bool,
    click: Option<Click>,
}

pub struct LargeView<'a, Message> {
    file: &'a Arc<LargeFile>,
    font_size: f32,
    font: Font,
    scale: f32,
    marks: Marks<'a>,
    reveal: Option<(u64, usize)>,
    held: Held,
    message: PhantomData<Message>,
}

impl<'a, Message> LargeView<'a, Message> {
    pub fn new(file: &'a Arc<LargeFile>, font_size: f32, font: Font, scale: f32) -> Self {
        Self { file, font_size, font, scale, marks: Marks::default(), reveal: None, held: Held::default(), message: PhantomData }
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
}

impl State {
    fn has_selection(&self) -> bool {
        self.selection.is_some_and(|selection| !selection.is_empty())
    }

    fn last_offset(&self, lines: usize) -> usize {
        lines.saturating_sub(self.visible)
    }

    /// The lines in view, read from disk only when the view moved.
    fn lines(&self, file: &Arc<LargeFile>) -> std::cell::Ref<'_, Vec<Line>> {
        let key = Arc::as_ptr(file) as usize;
        let fresh = self.window.borrow().as_ref().is_some_and(|window| {
            (window.file, window.first, window.count) == (key, self.offset, self.visible)
        });
        if !fresh {
            // A file that cannot be read now shows nothing rather than stale lines.
            let lines = file.read(self.offset, self.visible).unwrap_or_default();
            *self.window.borrow_mut() = Some(Window { file: key, first: self.offset, count: self.visible, lines });
        }
        std::cell::Ref::map(self.window.borrow(), |window| &window.as_ref().expect("window").lines)
    }

    /// What a press or a drag at `position` selects. Outside the rows it is the nearest one's.
    fn range_at(&self, file: &Arc<LargeFile>, bounds: Rectangle, position: Point, unit: Unit) -> Option<Range> {
        let lines = self.lines(file);
        let row = ((position.y - bounds.y - PADDING) / self.cell.height).floor().max(0.0) as usize;
        let row = row.min(lines.len().checked_sub(1)?);
        let x = ((position.x - bounds.x - TEXT_INSET) / self.cell.width).max(0.0);
        Some(selection::range_at(unit, &lines[row], self.offset + row, 0, None, x))
    }

    fn press(&mut self, file: &Arc<LargeFile>, bounds: Rectangle, position: Point) {
        let click = Click::new(position, Button::Left, self.click);
        self.click = Some(click);
        let unit = Unit::from(click.kind());
        self.selection = self.range_at(file, bounds, position, unit).map(|range| Selection::start(unit, range));
        self.selecting = self.selection.is_some();
    }

    /// Follows the pointer, scrolling a line at a time while it is above or below the text.
    fn drag(&mut self, file: &Arc<LargeFile>, bounds: Rectangle, position: Point) {
        if position.y < bounds.y {
            self.offset = self.offset.saturating_sub(1);
        } else if position.y > bounds.y + bounds.height {
            self.offset = (self.offset + 1).min(self.last_offset(file.len()));
        }
        let Some(unit) = self.selection.map(|selection| selection.unit()) else { return };
        if let (Some(range), Some(selection)) = (self.range_at(file, bounds, position, unit), &mut self.selection) {
            selection.extend(range, SELECTION_REACH);
        }
    }

    /// Reads the selected lines again, as only those in view are held.
    fn selected_text(&self, file: &LargeFile) -> Option<String> {
        let selection = self.selection.filter(|selection| !selection.is_empty())?;
        let (first, last) = selection.lines();
        let lines = file.read(first, last - first + 1).ok()?;
        Some(selection.text(&lines, first)).filter(|text| !text.is_empty())
    }
}

/// The matches on lines `first..first + count`, counted from `first`.
fn visible_matches(marks: Marks<'_>, first: usize, count: usize) -> (Vec<Match>, Option<usize>) {
    let start = marks.matches.partition_point(|item| item.line < first);
    let end = marks.matches.partition_point(|item| item.line < first + count);
    let shifted = marks.matches[start..end].iter().map(|item| Match { line: item.line - first, ..*item }).collect();
    let current = marks.current.filter(|current| (start..end).contains(current)).map(|current| current - start);
    (shifted, current)
}

impl<Message> Widget<Message, Theme, Renderer> for LargeView<'_, Message> {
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
            *state.raster.borrow_mut() =
                Some(Rasterizer::new(self.font, self.font_size * self.scale, to_pixels(state.cell.width), to_pixels(state.cell.height)));
        }
        let node = layout::atomic(limits, Length::Fill, Length::Fill);
        let size = node.size();
        state.columns = (((size.width - TEXT_INSET - 2.0 * PADDING) / state.cell.width).floor() as usize).max(1);
        state.visible = (((size.height - 2.0 * PADDING) / state.cell.height).floor() as usize).max(1);
        if let Some((token, line)) = self.reveal
            && state.revealed != Some(token)
        {
            state.revealed = Some(token);
            if line < state.offset || line >= state.offset + state.visible {
                state.offset = line.saturating_sub(state.visible / 3);
            }
        }
        state.offset = state.offset.min(state.last_offset(self.file.len()));
        if !state.selected_in.as_ref().is_some_and(|file| Arc::ptr_eq(file, self.file)) {
            state.selected_in = Some(self.file.clone());
            state.selection = None;
            state.selecting = false;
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
                state.wheel += match delta {
                    ScrollDelta::Lines { y, .. } => y * WHEEL_LINES,
                    ScrollDelta::Pixels { y, .. } => y / state.cell.height,
                };
                let whole = state.wheel.trunc();
                state.wheel -= whole;
                let offset = (state.offset as f64 - f64::from(whole)).clamp(0.0, state.last_offset(self.file.len()) as f64) as usize;
                if offset != state.offset {
                    state.offset = offset;
                    shell.request_redraw();
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                if let Some(position) = over {
                    state.press(self.file, bounds, position);
                    shell.request_redraw();
                    shell.capture_event();
                } else if state.selection.take().is_some() {
                    // A press elsewhere ends the selection, as it would start one there.
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.selecting => {
                if let Some(position) = cursor.position() {
                    state.drag(self.file, bounds, position);
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) if state.selecting => {
                state.selecting = false;
                match state.selected_text(self.file) {
                    Some(text) => clipboard.write(Clipboards::Primary, text),
                    None => state.selection = None,
                }
                shell.request_redraw();
            }
            // The terminal keeps the keyboard, but leaves these keys to a selection here, the newer
            // one, as a press in the terminal would have ended it.
            Event::Keyboard(_) if selection::copies(event) => {
                if let Some(text) = state.selected_text(self.file) {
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
        let lines = state.lines(self.file);
        let rows: Vec<VisualRow> = (0..lines.len()).map(VisualRow::whole).collect();
        let (matches, current) = visible_matches(self.marks, state.offset, lines.len());
        let marks = Marks { matches: &matches, current };
        let mut frame = build_frame(&lines, &rows, 0, rows.len(), state.columns, marks);
        if let Some(selection) = &state.selection {
            let shown = Shown { lines: &lines, rows: &rows, first: 0, count: rows.len(), columns: state.columns, base: state.offset };
            select_rows(&mut frame, shown, selection);
        }
        let origin = Point::new(bounds.x + TEXT_INSET, bounds.y + PADDING);
        if let Some(raster) = state.raster.borrow_mut().as_mut() {
            draw_rows(renderer, raster, &frame, origin, state.columns, rows.len(), state.scale, bounds);
        }
        let total = self.file.len();
        if total > state.visible {
            let height = (bounds.height * state.visible as f32 / total as f32).max(MIN_THUMB);
            let position = state.offset as f64 / (total - state.visible) as f64;
            let thumb = Rectangle {
                x: bounds.x + bounds.width - SCROLLBAR_WIDTH,
                y: bounds.y + (bounds.height - height) * position as f32,
                width: SCROLLBAR_WIDTH,
                height,
            };
            renderer.with_layer(bounds, |renderer| renderer.fill_quad(Quad { bounds: thumb, ..Quad::default() }, SCROLLBAR.color()));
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
        if cursor.is_over(layout.bounds()) { mouse::Interaction::Text } else { mouse::Interaction::default() }
    }
}

impl<'a, Message: 'a> From<LargeView<'a, Message>> for Element<'a, Message> {
    fn from(view: LargeView<'a, Message>) -> Self {
        Element::new(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_matches_in_view_are_marked_from_its_top() {
        let matches = [
            Match { line: 2, start: 0, length: 1 },
            Match { line: 10, start: 3, length: 1 },
            Match { line: 12, start: 0, length: 1 },
            Match { line: 40, start: 0, length: 1 },
        ];
        let (shown, current) = visible_matches(Marks { matches: &matches, current: Some(2) }, 10, 5);
        assert_eq!(shown, [Match { line: 0, start: 3, length: 1 }, Match { line: 2, start: 0, length: 1 }]);
        assert_eq!(current, Some(1));
        let (_, current) = visible_matches(Marks { matches: &matches, current: Some(3) }, 10, 5);
        assert_eq!(current, None);
    }
}

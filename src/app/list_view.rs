//! A scrolling list of one-line rows in the window's own font: the file tree and the changed
//! files. Only the rows in view are shaped and drawn, so a long list costs as little as a short one.

use std::cell::RefCell;
use std::sync::Arc;

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell};
use iced::mouse::{self, Button, ScrollDelta};
use iced::{Border, Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, alignment, window};

use super::icons::{Icon, picture};
use super::style::{CONTROL_RADIUS, FAINT, HOVER, SELECTED, SURFACE, TEXT_SIZE};
use super::top_bar::SEMIBOLD;
use crate::preview::lines::{MIN_THUMB, WHEEL_LINES};
use crate::preview::{ListRow, RowMark};

pub const ROW_HEIGHT: f32 = 24.0;
/// The space around the rows.
pub const PADDING: f32 = 4.0;
/// The space between a row's edge and what it shows.
const MARGIN: f32 = 8.0;
/// How far each level of folders moves its rows in.
const INDENT: f32 = 14.0;
/// The room for the arrow of a folder or the letter of a change.
const MARK_WIDTH: f32 = 18.0;
const ARROW: f32 = 11.0;
const SCROLLBAR_WIDTH: f32 = 4.0;

type Paragraph = <Renderer as text::Renderer>::Paragraph;

/// A piece of a row, shaped once: where it starts in the row, and its color.
type Shaped = (Paragraph, f32, Color);

/// The shaped rows in view, for as long as the same ones are.
struct Shown {
    source: Arc<Vec<ListRow>>,
    first: usize,
    rows: Vec<Vec<Shaped>>,
}

#[derive(Default)]
struct State {
    offset: usize,
    visible: usize,
    wheel: f32,
    hovered: Option<usize>,
    shown: RefCell<Option<Shown>>,
}

pub struct ListView<'a, Message> {
    rows: &'a Arc<Vec<ListRow>>,
    on_click: fn(usize) -> Message,
}

impl<'a, Message> ListView<'a, Message> {
    pub fn new(rows: &'a Arc<Vec<ListRow>>, on_click: fn(usize) -> Message) -> Self {
        Self { rows, on_click }
    }
}

fn color(rgb: alacritty_terminal::vte::ansi::Rgb) -> Color {
    Color::from_rgb8(rgb.r, rgb.g, rgb.b)
}

fn shape(words: &str, font: Font) -> Paragraph {
    Paragraph::with_text(text::Text {
        content: words,
        bounds: Size::INFINITE,
        size: Pixels(TEXT_SIZE),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Default,
        align_y: alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
}

fn shape_row(row: &ListRow, font: Font) -> Vec<Shaped> {
    let start = MARGIN + row.depth as f32 * INDENT;
    let mut shaped = Vec::with_capacity(row.line.pieces.len() + 1);
    if let RowMark::Letter(letter, tint) = row.mark {
        shaped.push((shape(&letter.to_string(), font), start, color(tint)));
    }
    let mut x = if row.mark == RowMark::None { start } else { start + MARK_WIDTH };
    for piece in &row.line.pieces {
        let paragraph = shape(&piece.text, if piece.style.bold { SEMIBOLD } else { font });
        let width = paragraph.min_width();
        shaped.push((paragraph, x, color(piece.style.color)));
        x += width;
    }
    shaped
}

impl State {
    fn limit(&self, count: usize) -> usize {
        count.saturating_sub(self.visible)
    }

    fn row_at(&self, bounds: Rectangle, cursor: mouse::Cursor, count: usize) -> Option<usize> {
        let at = cursor.position_over(bounds)?.y - bounds.y - PADDING;
        let row = self.offset + (at >= 0.0).then(|| (at / ROW_HEIGHT) as usize)?;
        (row < count).then_some(row)
    }

    fn scroll(&mut self, delta: ScrollDelta, count: usize) -> bool {
        self.wheel += match delta {
            ScrollDelta::Lines { y, .. } => y * WHEEL_LINES,
            ScrollDelta::Pixels { y, .. } => y / ROW_HEIGHT,
        };
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        let offset = (self.offset as f32 - whole).clamp(0.0, self.limit(count) as f32) as usize;
        std::mem::replace(&mut self.offset, offset) != offset
    }
}

impl<Message> Widget<Message, Theme, Renderer> for ListView<'_, Message> {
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
        let node = layout::atomic(limits, Length::Fill, Length::Fill);
        let state = tree.state.downcast_mut::<State>();
        state.visible = (((node.size().height - 2.0 * PADDING) / ROW_HEIGHT).floor() as usize).max(1);
        state.offset = state.offset.min(state.limit(self.rows.len()));
        node
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                if state.scroll(*delta, self.rows.len()) {
                    shell.request_redraw();
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                if let Some(row) = state.row_at(bounds, cursor, self.rows.len()) {
                    shell.publish((self.on_click)(row));
                    shell.capture_event();
                }
            }
            _ => {}
        }
        if matches!(event, Event::Mouse(_) | Event::Window(window::Event::RedrawRequested(_))) {
            let hovered = state.row_at(bounds, cursor, self.rows.len());
            if std::mem::replace(&mut state.hovered, hovered) != hovered {
                shell.request_redraw();
            }
        }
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
        let font = renderer.default_font();
        let in_view = self.rows.iter().skip(state.offset).take(state.visible);
        let mut shown = state.shown.borrow_mut();
        let count = in_view.len();
        let same = shown.as_ref().is_some_and(|shown| Arc::ptr_eq(&shown.source, self.rows) && shown.first == state.offset && shown.rows.len() == count);
        if !same {
            let rows = in_view.clone().map(|row| shape_row(row, font)).collect();
            *shown = Some(Shown { source: Arc::clone(self.rows), first: state.offset, rows });
        }
        let Some(shown) = shown.as_ref() else { return };
        renderer.with_layer(bounds, |renderer| {
            for (index, (row, shaped)) in in_view.zip(&shown.rows).enumerate() {
                let line = Rectangle { x: bounds.x + PADDING, y: bounds.y + PADDING + index as f32 * ROW_HEIGHT, width: bounds.width - 2.0 * PADDING, height: ROW_HEIGHT };
                let hovered = state.hovered == Some(state.offset + index);
                if row.selected || hovered {
                    let border = Border { radius: CONTROL_RADIUS.into(), ..Border::default() };
                    renderer.fill_quad(Quad { bounds: line, border, ..Quad::default() }, if row.selected { SELECTED } else { HOVER });
                }
                if let RowMark::Folder { open } = row.mark {
                    let arrow = picture(if open { Icon::Down } else { Icon::Next }, Size::new(ARROW, ARROW), FAINT, renderer);
                    let at = Vector::new(line.x + MARGIN + row.depth as f32 * INDENT, line.y + (ROW_HEIGHT - ARROW) / 2.0);
                    renderer.with_translation(at, |renderer| renderer.draw_geometry(arrow));
                }
                for (paragraph, x, color) in shaped {
                    let at = Point::new(line.x + x, line.y + (ROW_HEIGHT - paragraph.min_height()) / 2.0);
                    renderer.fill_paragraph(paragraph, at, *color, line);
                }
            }
            if self.rows.len() > state.visible {
                let height = (bounds.height * state.visible as f32 / self.rows.len() as f32).max(MIN_THUMB);
                let y = bounds.y + (bounds.height - height) * state.offset as f32 / state.limit(self.rows.len()) as f32;
                let thumb = Rectangle { x: bounds.x + bounds.width - SCROLLBAR_WIDTH, y, width: SCROLLBAR_WIDTH, height };
                renderer.fill_quad(Quad { bounds: thumb, ..Quad::default() }, SURFACE);
            }
        });
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, _viewport: &Rectangle, _renderer: &Renderer) -> mouse::Interaction {
        let row = tree.state.downcast_ref::<State>().row_at(layout.bounds(), cursor, self.rows.len());
        if row.is_some() { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

impl<'a, Message: 'a> From<ListView<'a, Message>> for Element<'a, Message> {
    fn from(view: ListView<'a, Message>) -> Self {
        Element::new(view)
    }
}

#[cfg(test)]
mod tests {
    use iced_test::Simulator;

    use super::*;
    use crate::preview::{Line, PLAIN};

    fn clicked(rows: &Arc<Vec<ListRow>>, y: f32, wheel: f32) -> Vec<usize> {
        let list = ListView::new(rows, |row| row);
        let mut ui: Simulator<'_, usize, Theme, Renderer> = Simulator::with_size(iced::Settings::default(), Size::new(200.0, 100.0), list);
        ui.point_at(Point::new(50.0, y));
        ui.simulate([Event::Mouse(mouse::Event::WheelScrolled { delta: ScrollDelta::Lines { x: 0.0, y: wheel } })]);
        ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    }

    #[test]
    fn a_click_reports_its_row_also_when_scrolled() {
        let row = |index: usize| ListRow { depth: 0, mark: RowMark::Blank, line: Line::plain(&index.to_string(), PLAIN), selected: false };
        let rows = Arc::new((0..10).map(row).collect::<Vec<_>>());
        assert_eq!(clicked(&rows, PADDING + ROW_HEIGHT * 1.5, 0.0), [1]);
        assert_eq!(clicked(&rows, PADDING + ROW_HEIGHT * 1.5, -1.0), [4]);
        assert_eq!(clicked(&rows, PADDING + 1.0, -100.0), [7], "the last three stay in view");
        let short = Arc::new(rows[..2].to_vec());
        assert!(clicked(&short, PADDING + ROW_HEIGHT * 2.5, 0.0).is_empty(), "below the last row");
    }
}

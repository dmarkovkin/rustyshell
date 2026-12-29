//! The iced widget that draws a terminal and turns input into [`Action`]s.

use std::cell::RefCell;

mod keys;
mod paint;
mod pointer;

use iced::advanced::input_method::{self, InputMethod, Purpose};
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer;
use iced::advanced::text::{self, LineHeight, Paragraph, Shaping, Wrapping};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::alignment::Vertical;
use iced::keyboard;
use iced::advanced::mouse::Click;
use iced::mouse;
use iced::{Element, Event, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, window};

use super::input::Shortcut;
use crate::preview::selection::Held;
use super::paths::PrintedPath;
use super::palette::ColorScheme;
use crate::look::Paint;
use super::links::Link;
use super::raster::Rasterizer;
use super::{GridSize, Terminal};
use alacritty_terminal::term::TermMode;

const PADDING: f32 = 4.0;

/// What the application must do in response to terminal input.
#[derive(Debug, Clone)]
pub enum Action {
    /// Text the user typed or pasted.
    Input(Vec<u8>),
    /// Protocol bytes that must not disturb the view.
    Send(Vec<u8>),
    Scroll(i32),
    Resize(GridSize),
    Shortcut(Shortcut),
    OpenLink(String),
    /// A path printed in the terminal, to show in the file panel.
    OpenPath(PrintedPath),
    /// The user clicked into the terminal, so the keyboard belongs here.
    Focus,
}

#[derive(Default)]
struct State {
    font_size: f32,
    font: Font,
    scale: f32,
    raster: RefCell<Option<Rasterizer>>,
    /// Images of the background for the margin around the rows, by their size in pixels.
    strips: RefCell<std::collections::HashMap<(u32, u32, Paint), iced::advanced::image::Handle>>,
    cell: Size,
    modifiers: keyboard::Modifiers,
    preedit: String,
    wheel: f32,
    click: Option<Click>,
    selecting: bool,
    /// The button a program is being told about, while it is held.
    reported_button: Option<u8>,
    reported_cell: Option<(usize, usize)>,
    link: Option<Link>,
    /// Whether printed paths can be opened.
    files: bool,
}

pub struct TerminalView<'a> {
    terminal: &'a Terminal,
    font_size: f32,
    font: Font,
    /// Physical pixels per logical unit.
    scale: f32,
    /// False while another widget owns the keyboard.
    keyboard: bool,
    palette: ColorScheme,
    /// A preview's selection, which the copy keys copy instead while it is held.
    preview: Held,
    /// Whether printed paths can be opened.
    files: bool,
}

impl<'a> TerminalView<'a> {
    pub fn new(terminal: &'a Terminal, font_size: f32, font: Font, scale: f32, keyboard: bool, palette: ColorScheme) -> Self {
        Self { terminal, font_size, font, scale, keyboard, palette, preview: Held::default(), files: true }
    }

    /// Takes printed paths for links only if they name `files` of this computer.
    pub fn opening(mut self, files: bool) -> Self {
        self.files = files;
        self
    }

    /// Leaves Ctrl+C and the copy keys to a preview while it holds a selection.
    pub fn beside(mut self, preview: Held) -> Self {
        self.preview = preview;
        self
    }
}

/// The size of a cell in logical units, rounded to whole physical pixels.
pub(crate) fn cell_size(font_size: f32, font: Font, scale: f32) -> Size {
    const SAMPLE: usize = 64;
    let paragraph = <Renderer as text::Renderer>::Paragraph::with_text(text::Text {
        content: "M".repeat(SAMPLE).as_str(),
        bounds: Size::INFINITE,
        size: Pixels(font_size),
        line_height: LineHeight::Relative(1.25),
        font,
        align_x: text::Alignment::Left,
        align_y: Vertical::Top,
        shaping: Shaping::Basic,
        wrapping: Wrapping::None,
    });
    let measured = paragraph.min_bounds();
    let to_pixels = |logical: f32| (logical * scale).round().max(1.0) / scale;
    Size::new(to_pixels(measured.width / SAMPLE as f32), to_pixels(measured.height))
}

/// How many cells fit, or nothing where no text does. Windows gives a minimized window no size at
/// all, and a console made that small wraps its text to two columns and forgets the rest: a
/// prompt came back as its last three letters.
fn grid_size(bounds: Size, cell: Size) -> Option<GridSize> {
    if bounds.width < 2.0 * (PADDING + cell.width) || bounds.height < 2.0 * PADDING + cell.height {
        return None;
    }
    let fit = |space: f32, unit: f32| ((space - 2.0 * PADDING) / unit).floor().clamp(2.0, 1000.0);
    Some(GridSize {
        columns: fit(bounds.width, cell.width) as u16,
        lines: fit(bounds.height, cell.height) as u16,
        cell_width: cell.width.ceil() as u16,
        cell_height: cell.height as u16,
    })
}

fn grid_origin(bounds: Rectangle) -> Point {
    bounds.position() + Vector::new(PADDING, PADDING)
}

impl State {
    fn cell_bounds(&self, origin: Point, row: usize, column: usize, cells: usize) -> Rectangle {
        Rectangle {
            x: origin.x + column as f32 * self.cell.width,
            y: origin.y + row as f32 * self.cell.height,
            width: cells as f32 * self.cell.width,
            height: self.cell.height,
        }
    }

    fn request_input_method(&self, terminal: &Terminal, origin: Point, shell: &mut Shell<'_, Action>) {
        let point = terminal.with_term(|term| term.grid().cursor.point);
        let row = point.line.0.max(0) as usize;
        let cursor = self.cell_bounds(origin, row, point.column.0, 1);
        let preedit = (!self.preedit.is_empty()).then_some(input_method::Preedit {
            content: self.preedit.as_str(),
            selection: None,
            text_size: Some(Pixels(self.font_size)),
        });
        shell.request_input_method(&InputMethod::Enabled {
            cursor,
            purpose: Purpose::Terminal,
            preedit,
        });
    }

    /// Tells programs that asked about focus. Keys need no such check: the window system
    /// sends them only to the focused window.
    fn report_focus(terminal: &Terminal, focused: bool, shell: &mut Shell<'_, Action>) {
        if terminal.mode().contains(TermMode::FOCUS_IN_OUT) {
            let report: &[u8] = if focused { b"\x1b[I" } else { b"\x1b[O" };
            shell.publish(Action::Send(report.to_vec()));
        }
    }
}

impl Widget<Action, Theme, Renderer> for TerminalView<'_> {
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
        }
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Action>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        if let Some(grid) = grid_size(bounds.size(), state.cell)
            && self.terminal.size() != grid
        {
            shell.publish(Action::Resize(grid));
        }
        let origin = grid_origin(bounds);
        state.files = self.files;

        match event {
            // Also while the keyboard is elsewhere: a click on a link does not need it.
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                state.refresh_link(self.terminal, origin, cursor.position_over(bounds), shell);
            }
            Event::Keyboard(event) if self.keyboard => {
                state.handle_key(self.terminal, event, self.preview.get(), clipboard, shell);
                state.refresh_link(self.terminal, origin, cursor.position_over(bounds), shell);
            }
            Event::Mouse(event) => {
                state.handle_mouse(self.terminal, event, cursor, bounds, clipboard, shell);
            }
            Event::InputMethod(input_method::Event::Preedit(text, _)) => {
                state.preedit.clone_from(text);
            }
            Event::InputMethod(input_method::Event::Commit(text)) => {
                state.preedit.clear();
                shell.publish(Action::Input(text.as_bytes().to_vec()));
            }
            Event::Window(window::Event::Focused) => State::report_focus(self.terminal, true, shell),
            Event::Window(window::Event::Unfocused) => State::report_focus(self.terminal, false, shell),
            Event::Window(window::Event::RedrawRequested(_)) if self.keyboard => {
                state.request_input_method(self.terminal, origin, shell);
            }
            _ => {}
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
        state.paint(self.terminal, renderer, layout.bounds(), self.palette);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::default();
        }
        if tree.state.downcast_ref::<State>().link.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::Text
        }
    }
}

impl<'a> From<TerminalView<'a>> for Element<'a, Action> {
    fn from(view: TerminalView<'a>) -> Self {
        Element::new(view)
    }
}

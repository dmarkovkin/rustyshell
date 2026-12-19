//! The frame of the terminal's pane, drawn so that nothing lies under the terminal itself.
//!
//! The renderer works on the CPU and redraws every shape that touches a changed area in full:
//! a filled card under the terminal, or even an empty one with a border, would be filled again across
//! its whole area for each frame of output, which took most of a frame's time. So this frame is
//! only its edge, made of pieces that are each small: four round corners and four strips in
//! the pane's color. What is inside fills itself: the header has a background and
//! the terminal draws its rows and the margin around them.

use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{Renderer as _, mouse};
use iced::{Border, Element, Length, Rectangle, Renderer, Size, Theme};

use super::style::{BASE, PANE_RADIUS};

/// How far the strips reach under the content, so no gap opens where the two are rounded to
/// whole pixels differently.
const UNDER: f32 = 2.0;

pub struct PaneFrame {
    /// The width of the edge the content leaves free.
    inset: f32,
}

impl PaneFrame {
    pub fn new(inset: f32) -> Self {
        Self { inset }
    }
}

impl<Message> Widget<Message, Theme, Renderer> for PaneFrame {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &Limits) -> Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let radius = PANE_RADIUS.min(bounds.width / 2.0).min(bounds.height / 2.0);
        let (left, top, right, bottom) = (bounds.x, bounds.y, bounds.x + bounds.width, bounds.y + bounds.height);
        let (across, down) = (bounds.width - 2.0 * radius, bounds.height - 2.0 * radius);
        let thick = self.inset + UNDER;
        // Each corner is a small disc. Only its outer quarter stays visible: the strips and the
        // content cover the rest.
        let disc = 2.0 * radius;
        let border = Border { radius: radius.into(), ..Border::default() };
        for (x, y) in [(left, top), (right - disc, top), (left, bottom - disc), (right - disc, bottom - disc)] {
            let quad = Quad { bounds: Rectangle { x, y, width: disc, height: disc }, border, ..Quad::default() };
            renderer.fill_quad(quad, BASE);
        }
        let mut fill = |x: f32, y: f32, width: f32, height: f32| {
            if width > 0.0 && height > 0.0 {
                renderer.fill_quad(Quad { bounds: Rectangle { x, y, width, height }, ..Quad::default() }, BASE);
            }
        };
        fill(left + radius, top, across, thick);
        fill(left + radius, bottom - thick, across, thick);
        fill(left, top + radius, thick, down);
        fill(right - thick, top + radius, thick, down);
    }
}

impl<'a, Message: 'a> From<PaneFrame> for Element<'a, Message> {
    fn from(frame: PaneFrame) -> Self {
        Element::new(frame)
    }
}

//! The card of the workspace, drawn so that nothing lies under the terminal itself.
//!
//! The renderer works on the CPU and redraws every shape that touches a changed area in full:
//! a filled card under the terminal, or even an empty one with a border, would be filled again across
//! its whole area for each frame of output, which took most of a frame's time. So this card is
//! only what surrounds the terminal, made of pieces that are each small: the bar on top, four
//! round corners, strips in the card's color, the outline and the line beside the file panel.
//! What is inside fills itself: the terminal draws its rows and the margin around them.

use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{Renderer as _, mouse};
use iced::{Border, Element, Length, Rectangle, Renderer, Size, Theme};

use super::style::{BASE, LINE, PANE_RADIUS};
use crate::look::Shade;

/// How far the strips reach under the content, so no gap opens where the two are rounded to
/// whole pixels differently.
const UNDER: f32 = 2.0;
/// The outline and the lines between the parts.
pub const HAIRLINE: f32 = 1.0;

pub struct PaneFrame {
    /// The width of the edge the content leaves free.
    pub inset: f32,
    /// The height of the bar on top, which has a line below it.
    pub bar: f32,
    /// The gap between the terminal and a panel at its right: how far from the card's right
    /// edge it ends, and its width.
    pub gap: Option<(f32, f32)>,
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
        let border = Border { radius: radius.into(), width: HAIRLINE, color: LINE.into() };
        for (x, y) in [(left, top), (right - disc, top), (left, bottom - disc), (right - disc, bottom - disc)] {
            let quad = Quad { bounds: Rectangle { x, y, width: disc, height: disc }, border, ..Quad::default() };
            renderer.fill_quad(quad, BASE.color());
        }
        let mut fill = |x: f32, y: f32, width: f32, height: f32, color: Shade| {
            if width > 0.0 && height > 0.0 {
                renderer.fill_quad(Quad { bounds: Rectangle { x, y, width, height }, ..Quad::default() }, color.color());
            }
        };
        let under_bar = top + self.bar;
        fill(left + radius, top, across, radius, BASE);
        fill(left, top + radius, bounds.width, self.bar - radius, BASE);
        fill(left + radius, bottom - thick, across, thick, BASE);
        fill(left, top + radius, thick, down, BASE);
        fill(right - thick, top + radius, thick, down, BASE);
        if let Some((end, width)) = self.gap {
            let x = right - end - width;
            fill(x - UNDER, under_bar, width + 2.0 * UNDER, bottom - thick - under_bar, BASE);
            fill((x + width / 2.0).floor(), under_bar, HAIRLINE, bottom - under_bar, LINE);
        }
        fill(left, under_bar, bounds.width, HAIRLINE, LINE);
        fill(left + radius, top, across, HAIRLINE, LINE);
        fill(left + radius, bottom - HAIRLINE, across, HAIRLINE, LINE);
        fill(left, top + radius, HAIRLINE, down, LINE);
        fill(right - HAIRLINE, top + radius, HAIRLINE, down, LINE);
    }
}

impl<'a, Message: 'a> From<PaneFrame> for Element<'a, Message> {
    fn from(frame: PaneFrame) -> Self {
        Element::new(frame)
    }
}

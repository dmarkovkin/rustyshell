//! A window that drops from a button or a row, over the rest of the application.
//!
//! It opens below what it belongs to, moves aside to stay inside the application's window, and
//! closes with Escape or a click elsewhere, which does nothing else.

use std::cell::RefCell;

use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::overlay::{self, Overlay};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, renderer};
use iced::keyboard::{self, key::Named};
use iced::widget::container;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use super::{Message, style};

/// The space between the window and what it belongs to, and to the edges.
const SPACE: f32 = 6.0;
/// With less room than this below, the window may cover what it belongs to.
const ENOUGH_HEIGHT: f32 = 320.0;

pub struct Popover<'a> {
    /// What the window belongs to, then the window itself while it is open.
    parts: Vec<Element<'a, Message>>,
}

/// Shows `window` below `base`. The base keeps its state as the window comes and goes.
pub fn popover<'a>(base: Element<'a, Message>, window: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let window = window.map(|content| container(content).style(style::dialog).into());
    Element::new(Popover { parts: std::iter::once(base).chain(window).collect() })
}

impl Widget<Message, Theme, Renderer> for Popover<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }

    fn size(&self) -> Size<Length> {
        self.parts[0].as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.parts[0].as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        self.parts[0].as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.parts[0].as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.parts[0].as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.parts[0].as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.parts[0].as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let mut parts = self.parts.iter_mut().zip(tree.children.iter_mut());
        let (base, base_tree) = parts.next()?;
        let Some((content, tree)) = parts.next() else {
            return base.as_widget_mut().overlay(base_tree, layout, renderer, viewport, translation);
        };
        // The hint of the button that opened the window would lie where the window does.
        let anchor = layout.bounds() + translation;
        Some(overlay::Element::new(Box::new(Window { shown: RefCell::new((content, tree)), anchor })))
    }
}

/// The open window, and over it what its own content shows, such as the hint of a button. The
/// two are one overlay: were the hint nested in the window, iced would ask only the hint for the
/// cursor's shape, and what lies below them both would answer.
struct Window<'a, 'b> {
    /// Asking for what the content shows over itself takes it mutably, also while drawing.
    shown: RefCell<(&'b mut Element<'a, Message>, &'b mut Tree)>,
    /// What the window belongs to.
    anchor: Rectangle,
}

/// The window's own layout, and that of what it shows over itself.
fn layouts(layout: Layout<'_>) -> (Layout<'_>, Option<Layout<'_>>) {
    let mut children = layout.children();
    (children.next().expect("the window's layout"), children.next())
}

/// What the content of a window shows over it.
fn over<'c>(content: &'c mut Element<'_, Message>, tree: &'c mut Tree, window: Layout<'c>, renderer: &Renderer) -> Option<overlay::Nested<'c, Message, Theme, Renderer>> {
    content.as_widget_mut().overlay(tree, window, renderer, &window.bounds(), Vector::ZERO).map(overlay::Nested::new)
}

/// Where a window of `size` goes: below its anchor and in line with it, moved to fit.
fn place(anchor: Rectangle, size: Size, within: Size) -> Point {
    let fit = |wanted: f32, length: f32, room: f32| wanted.min(room - SPACE - length).max(SPACE);
    Point::new(fit(anchor.x, size.width, within.width), fit(anchor.y + anchor.height + SPACE, size.height, within.height))
}

impl Overlay<Message, Theme, Renderer> for Window<'_, '_> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> Node {
        let (content, tree) = self.shown.get_mut();
        let whole = bounds.height - 2.0 * SPACE;
        let below = bounds.height - self.anchor.y - self.anchor.height - 2.0 * SPACE;
        let height = if below >= ENOUGH_HEIGHT { below.min(whole) } else { whole };
        let limits = layout::Limits::new(Size::ZERO, Size::new((bounds.width - 2.0 * SPACE).max(0.0), height.max(0.0)));
        let node = content.as_widget_mut().layout(tree, renderer, &limits);
        let at = place(self.anchor, node.size(), bounds);
        let window = node.move_to(at);
        let over = over(content, tree, Layout::new(&window), renderer).map(|mut over| over.layout(renderer, bounds));
        Node::with_children(bounds, std::iter::once(window).chain(over).collect())
    }

    fn draw(&self, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor) {
        let (content, tree) = &mut *self.shown.borrow_mut();
        let (window, over_layout) = layouts(layout);
        // A layer of its own, as the texts of one layer lie over all of its grounds. It is larger
        // than the window, whose smooth edge it would cut.
        renderer::Renderer::with_layer(renderer, layout.bounds(), |renderer| {
            content.as_widget().draw(tree, renderer, theme, style, window, cursor, &window.bounds());
        });
        if let Some((mut over, layout)) = over(content, tree, window, renderer).zip(over_layout) {
            over.draw(renderer, theme, style, layout, cursor);
        }
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        let (content, tree) = self.shown.get_mut();
        let (window, over_layout) = layouts(layout);
        content.as_widget_mut().operate(tree, window, renderer, operation);
        if let Some((mut over, layout)) = over(content, tree, window, renderer).zip(over_layout) {
            over.operate(layout, renderer, operation);
        }
    }

    fn update(&mut self, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>) {
        let (content, tree) = self.shown.get_mut();
        let (window, over_layout) = layouts(layout);
        let mut inside = cursor;
        if let Some((mut over, layout)) = over(content, tree, window, renderer).zip(over_layout) {
            over.update(event, layout, cursor, renderer, clipboard, shell);
            if over.mouse_interaction(layout, cursor, renderer) != mouse::Interaction::None {
                inside = mouse::Cursor::Unavailable;
            }
        }
        if shell.is_event_captured() {
            return;
        }
        content.as_widget_mut().update(tree, event, window, inside, renderer, clipboard, shell, &window.bounds());
        if shell.is_event_captured() {
            return;
        }
        let closes = match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => !cursor.is_over(window.bounds()),
            Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(Named::Escape), .. }) => true,
            _ => false,
        };
        if closes {
            shell.publish(Message::Escape);
            // The button it belongs to would open it again.
            shell.capture_event();
        }
    }

    fn mouse_interaction(&self, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        let (content, tree) = &mut *self.shown.borrow_mut();
        let (window, over_layout) = layouts(layout);
        if let Some((mut over, layout)) = over(content, tree, window, renderer).zip(over_layout) {
            let above = over.mouse_interaction(layout, cursor, renderer);
            if above != mouse::Interaction::None {
                return above;
            }
        }
        if !cursor.is_over(window.bounds()) {
            return mouse::Interaction::None;
        }
        // Anything but `None` keeps what lies below from taking the cursor.
        content.as_widget().mouse_interaction(tree, window, cursor, &window.bounds(), renderer).max(mouse::Interaction::Idle)
    }

    /// Over the hints of the buttons beside the one it belongs to.
    fn index(&self) -> f32 {
        2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_opens_below_and_stays_inside() {
        let within = Size::new(1000.0, 700.0);
        let anchor = |x, y| Rectangle { x, y, width: 80.0, height: 30.0 };
        assert_eq!(place(anchor(100.0, 10.0), Size::new(200.0, 300.0), within), Point::new(100.0, 46.0));
        assert_eq!(place(anchor(900.0, 10.0), Size::new(200.0, 300.0), within), Point::new(794.0, 46.0));
        assert_eq!(place(anchor(10.0, 650.0), Size::new(200.0, 300.0), within), Point::new(10.0, 394.0));
    }
}

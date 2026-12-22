//! A window over the application. A click outside it closes it.
//!
//! The application behind is not dimmed and the window casts no shadow: the CPU renderer
//! draws both unevenly over cached row images. A bright border sets the window apart.

use iced::widget::{center, container, mouse_area, opaque};
use iced::{Element, Length};

use super::Message;
use super::style;

/// How far below the window's top edge [`modal_on_top`] opens.
const FROM_TOP: f32 = 64.0;

/// A window whose content reaches its edges. It hangs from the top, so it stays in place while
/// its height changes with what it lists.
pub fn modal_on_top(content: Element<'_, Message>, width: f32) -> Element<'_, Message> {
    let window = container(content).width(width).padding(1).style(style::dialog);
    let area = container(opaque(window)).center_x(Length::Fill).height(Length::Fill).padding(iced::Padding { top: FROM_TOP, ..iced::Padding::ZERO });
    opaque(mouse_area(area).on_press(Message::Escape))
}

/// A window in the middle whose content reaches its edges.
pub fn modal_edge_to_edge(content: Element<'_, Message>, width: f32) -> Element<'_, Message> {
    centered(container(content).padding(1), width)
}

pub fn modal(content: Element<'_, Message>, width: f32) -> Element<'_, Message> {
    centered(container(content).padding(16), width)
}

fn centered<'a>(window: iced::widget::Container<'a, Message>, width: f32) -> Element<'a, Message> {
    let window = window.width(width).style(style::dialog);
    let area = container(center(opaque(window))).width(Length::Fill).height(Length::Fill);
    opaque(mouse_area(area).on_press(Message::Escape))
}

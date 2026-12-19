//! A window over the application. A click outside it closes it.
//!
//! The application behind is not dimmed and the window casts no shadow: the CPU renderer
//! draws both unevenly over cached row images. A bright border sets the window apart.

use iced::widget::{center, container, mouse_area, opaque};
use iced::{Element, Length};

use super::Message;
use super::style;

pub fn modal(content: Element<'_, Message>, width: f32) -> Element<'_, Message> {
    let window = container(content).width(width).padding(16).style(style::dialog);
    let area = container(center(opaque(window))).width(Length::Fill).height(Length::Fill);
    opaque(mouse_area(area).on_press(Message::Escape))
}

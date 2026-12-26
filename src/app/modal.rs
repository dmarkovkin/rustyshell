//! A window over the application, and the parts every such window is made of: its title, its
//! fields, its buttons and the line at its bottom. A click outside it closes it.
//!
//! The application behind is not dimmed and the window casts no shadow: the CPU renderer
//! draws both unevenly over cached row images. A bright border sets the window apart.

use iced::widget::{Button, Column, Row, TextInput, button, center, column, container, mouse_area, opaque, row, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use super::Message;
use super::icons::{Icon, SMALL, icon, row_button};
use super::style::{self, BRIGHT, ERROR, FAINT, LINE, MUTED, SMALL_TEXT_SIZE, SURFACE, TEXT, TEXT_SIZE};
use super::top_bar::SEMIBOLD;

/// How far below the application's top edge a window opens.
const FROM_TOP: f32 = 64.0;
const KEY_SIZE: f32 = 11.0;
pub const TITLE_SIZE: f32 = 15.0;
/// The space around a field's text, and above and below that of a button beside it.
const FIELD_PADDING: u16 = 7;

/// A window whose content reaches its edges. It hangs from the top, so it stays in place while
/// its height changes with what it lists.
pub fn modal(content: Element<'_, Message>, width: f32) -> Element<'_, Message> {
    let window = container(content).width(width).padding(1).style(style::dialog);
    let area = container(opaque(window)).center_x(Length::Fill).height(Length::Fill).padding(Padding { top: FROM_TOP, ..Padding::ZERO });
    opaque(mouse_area(area).on_press(Message::Escape))
}

/// A window of a fixed height in the middle, whose content reaches its edges.
pub fn modal_in_the_middle(content: Element<'_, Message>, width: f32) -> Element<'_, Message> {
    let window = container(content).padding(1).width(width).style(style::dialog);
    let area = container(center(opaque(window))).width(Length::Fill).height(Length::Fill);
    opaque(mouse_area(area).on_press(Message::Escape))
}

/// The words a window begins with.
pub fn heading<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words).size(TITLE_SIZE).color(BRIGHT).font(SEMIBOLD).into()
}

/// A window's title, with what it is `about` in quieter words, and the button that closes it.
pub fn title<'a>(words: impl text::IntoFragment<'a>, about: &'a str) -> Element<'a, Message> {
    let about = text(about).size(TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None);
    row![heading(words), container(about).clip(true).width(Length::Fill), row_button(Icon::Close, MUTED, Message::Escape)]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
}

/// A window of `body` with its last line set apart.
pub fn parts<'a>(body: Column<'a, Message>, footer: Element<'a, Message>) -> Element<'a, Message> {
    column![body.spacing(12).padding([14, 18]), style::stripe(1.0, LINE), footer].into()
}

/// A window's last line: what is good to know on the left, the buttons on the right.
pub fn footer<'a>(note: Element<'a, Message>, buttons: Row<'a, Message>) -> Element<'a, Message> {
    let line = row![container(note).width(Length::Fill), buttons.spacing(6)].spacing(16).align_y(Alignment::Center);
    container(line).padding(Padding { top: 8.0, bottom: 8.0, left: 18.0, right: 10.0 }).into()
}

/// What went wrong, or else what is good to know. It lies in the last line, so nothing above
/// moves when it changes.
pub fn note<'a>(problem: Option<&'a str>, otherwise: &'a str) -> Element<'a, Message> {
    problem.map_or_else(|| hint(otherwise), error)
}

pub fn hint<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words).size(SMALL_TEXT_SIZE).color(FAINT).into()
}

pub fn error<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words).size(SMALL_TEXT_SIZE).color(ERROR).into()
}

/// A part of a window under its name.
pub fn named<'a>(name: &'a str, part: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    column![text(name).size(SMALL_TEXT_SIZE).color(MUTED), part.into()].spacing(5).into()
}

pub fn field<'a>(placeholder: &str, value: &str) -> TextInput<'a, Message> {
    text_input(placeholder, value).size(TEXT_SIZE).padding(FIELD_PADDING).style(style::input)
}

/// A field with the buttons that belong to it.
pub fn beside<'a>(field: TextInput<'a, Message>, buttons: impl IntoIterator<Item = Button<'a, Message>>) -> Element<'a, Message> {
    row![field].extend(buttons.into_iter().map(Element::from)).spacing(6).align_y(Alignment::Center).into()
}

/// A button in a window's body, as high as a field.
pub fn side<'a>(label: impl text::IntoFragment<'a>, message: Message) -> Button<'a, Message> {
    button(text(label).size(TEXT_SIZE).wrapping(text::Wrapping::None)).padding([FIELD_PADDING, 12]).style(style::raised).on_press(message)
}

pub fn side_with_icon(kind: Icon, label: &str, message: Message) -> Button<'_, Message> {
    let content = row![icon(kind, SMALL, TEXT), text(label).size(TEXT_SIZE).wrapping(text::Wrapping::None)].spacing(7).align_y(Alignment::Center);
    button(content).padding([FIELD_PADDING, 12]).style(style::raised).on_press(message)
}

/// The button that leaves things as they are.
pub fn quiet(label: &str, message: Message) -> Element<'_, Message> {
    button(text(label).size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(message).into()
}

/// The button that does what the window is for.
pub fn main(label: &str, message: Message) -> Element<'_, Message> {
    button(text(label).size(TEXT_SIZE)).padding([6, 14]).style(style::primary).on_press(message).into()
}

/// The same where it ends or opens up something.
pub fn main_with_care(label: &str, message: Message) -> Element<'_, Message> {
    button(text(label).size(TEXT_SIZE)).padding([6, 14]).style(style::danger).on_press(message).into()
}

/// One of a few choices, on the ground [`style::segments`] lays under them.
pub fn choice<'a>(label: impl text::IntoFragment<'a>, chosen: bool, message: Message) -> Element<'a, Message> {
    button(text(label).size(SMALL_TEXT_SIZE)).padding([4, 10]).style(style::choice(chosen)).on_press(message).into()
}

/// A key as it is drawn on a keyboard.
pub fn key(name: &str) -> Element<'_, Message> {
    let word = text(name).size(KEY_SIZE).color(FAINT).wrapping(text::Wrapping::None);
    container(word).padding([1, 6]).style(style::card(iced::Color::TRANSPARENT, SURFACE)).into()
}

pub fn key_hint<'a>(name: &'a str, does: &'a str) -> Element<'a, Message> {
    row![key(name), hint(does)].spacing(6).align_y(Alignment::Center).into()
}

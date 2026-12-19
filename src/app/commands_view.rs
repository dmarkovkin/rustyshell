//! Draws the command library window.

use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length};

use super::commands::{CommandMessage, Palette, alias_input_id, query_input_id};
use super::modal::modal;
use super::icons::{Icon, row_button};
use super::style::{self, BRANCH, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE};
use super::Message;
use crate::library::SavedCommand;

const WIDTH: f32 = 680.0;
const LIST_HEIGHT: f32 = 300.0;
const ALIAS_WIDTH: f32 = 120.0;

fn send(message: CommandMessage) -> Message {
    Message::Commands(message)
}

fn small_button(label: &str, color: iced::Color, message: CommandMessage) -> Element<'_, Message> {
    button(text(label).size(SMALL_TEXT_SIZE).color(color)).padding([3, 7]).style(style::plain).on_press(send(message)).into()
}

fn command_row<'a>(palette: &Palette, index: usize, item: &'a SavedCommand, selected: bool) -> Element<'a, Message> {
    let line = row![
        container(text(item.alias.as_str()).size(TEXT_SIZE).color(BRANCH)).width(ALIAS_WIDTH).clip(true),
        container(text(item.command.lines().next().unwrap_or_default()).size(TEXT_SIZE).font(iced::Font::MONOSPACE).color(MUTED).wrapping(text::Wrapping::None))
            .width(Length::Fill)
            .clip(true),
    ]
    .spacing(8);
    let paste = button(line)
        .padding([4, 8])
        .width(Length::Fill)
        .style(style::item(selected))
        .on_press(send(CommandMessage::Paste { index, run: false }));
    let removing = palette.confirming.as_deref() == Some(item.alias.as_str());
    let remove = if removing { ("remove?", ERROR) } else { ("−", FAINT) };
    row![
        paste,
        small_button("edit", FAINT, CommandMessage::Edit(index)),
        small_button("run", MUTED, CommandMessage::Paste { index, run: true }),
        small_button(remove.0, remove.1, CommandMessage::Remove(item.alias.clone())),
    ]
    .spacing(2)
    .align_y(Alignment::Center)
    .into()
}

pub fn commands_dialog<'a>(palette: &'a Palette, library: &'a [SavedCommand], shown: &[usize]) -> Element<'a, Message> {
    let close = row_button(Icon::Close, MUTED, Message::Escape);
    let title = row![container(text("Commands").size(TEXT_SIZE).color(TEXT)).width(Length::Fill), close]
        .align_y(Alignment::Center);
    let query = text_input("alias or text", &palette.query)
        .id(query_input_id())
        .size(TEXT_SIZE)
        .padding(6)
        .style(style::input)
        .on_input(|query| send(CommandMessage::Query(query)))
        .on_submit(send(CommandMessage::Submit));
    let list: Element<'_, Message> = if library.is_empty() {
        text("No commands yet. Add one below.").size(SMALL_TEXT_SIZE).color(FAINT).into()
    } else if shown.is_empty() {
        text("Nothing matches.").size(SMALL_TEXT_SIZE).color(FAINT).into()
    } else {
        let rows = shown.iter().enumerate().map(|(position, &index)| {
            command_row(palette, index, &library[index], position == palette.selected)
        });
        scrollable(column(rows).spacing(2)).height(Length::Shrink).into()
    };
    let field = |placeholder, value, message: fn(String) -> CommandMessage| {
        text_input(placeholder, value)
            .size(TEXT_SIZE)
            .padding(6)
            .style(style::input)
            .on_input(move |value| send(message(value)))
            .on_submit(send(CommandMessage::Save))
    };
    let editor = row![
        field("alias", &palette.alias, CommandMessage::Alias).id(alias_input_id()).width(ALIAS_WIDTH),
        field("command", &palette.command, CommandMessage::Command),
        button(text("save").size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(send(CommandMessage::Save)),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    let mut items = column![title, query, container(list).max_height(LIST_HEIGHT), editor].spacing(10);
    if let Some(error) = &palette.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    let hint = "Enter pastes the selected command, run also presses Enter. \
                Saving an existing alias replaces it. Ctrl+Shift+P opens this list.";
    modal(items.push(text(hint).size(SMALL_TEXT_SIZE).color(FAINT)).into(), WIDTH)
}

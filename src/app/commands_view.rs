//! Draws the search window: what was found, or the form that writes a command.

use iced::widget::{button, column, container, hover, row, text, text_input};
use iced::{Alignment, Element, Font, Length, Theme};

use super::Message;
use super::commands::{CommandMessage, Editor, Entry, Found, HEADING_HEIGHT, Palette, alias_input_id, line_id, list_id, query_input_id};
use super::icons::{Icon, SMALL, icon, row_tool};
use super::marks::{self, mark};
use super::modal::{field, footer, hint, key, key_hint, main, modal, named, note, parts, quiet, title};
use super::style::{self, ACCENT, BRIGHT, ERROR, FAINT, LINE, MUTED, SMALL_TEXT_SIZE, TEXT_SIZE};
use super::tile_view;
use super::top_bar::SEMIBOLD;
use crate::library::SavedCommand;
use crate::look::Shade;

const WIDTH: f32 = 680.0;
const LIST_HEIGHT: f32 = 360.0;
const LINE_HEIGHT: f32 = 34.0;
const TITLE_WIDTH: f32 = 170.0;
const QUERY_SIZE: f32 = 15.0;
pub const EDIT: &str = "Edit command";
pub const REMOVE: &str = "Remove command";

fn send(message: CommandMessage) -> Message {
    Message::Commands(message)
}

/// Splits `words` around the first place `query` is found, whatever its case. Letters whose
/// small form takes another number of bytes are not searched past.
fn around<'a>(words: &'a str, query: &str) -> Option<(&'a str, &'a str, &'a str)> {
    let (query, small) = (query.trim().to_lowercase(), words.to_lowercase());
    if query.is_empty() || small.len() != words.len() {
        return None;
    }
    let start = small.find(&query)?;
    let end = start + query.len();
    Some((words.get(..start)?, words.get(start..end)?, words.get(end..)?))
}

/// Text with what was searched for picked out. In a monospace font the color alone does it, as
/// not every one has a face between plain and bold.
fn marked(words: &str, query: &str, size: f32, color: Shade, font: Font) -> Element<'static, Message> {
    let piece = |words: &str, color: Shade, font: Font| text(words.to_owned()).size(size).color(color).font(font).wrapping(text::Wrapping::None);
    let strong = if font == Font::MONOSPACE { font } else { SEMIBOLD };
    match around(words, query) {
        Some((before, found, after)) => row![
            piece(before, color, font),
            piece(found, ACCENT, strong),
            piece(after, color, font),
        ]
        .into(),
        None => piece(words, color, font).into(),
    }
}

/// The buttons over the end of a command's line, on the line's own color.
fn command_buttons<'a>(palette: &Palette, index: usize, alias: &str, selected: bool) -> Element<'a, Message> {
    let remove: Element<'_, Message> = if palette.confirming.as_deref() == Some(alias) {
        button(text("remove?").size(SMALL_TEXT_SIZE).color(ERROR)).padding([3, 7]).style(style::plain).on_press(send(CommandMessage::Remove(alias.to_owned()))).into()
    } else {
        row_tool(Icon::Minus, REMOVE, MUTED, send(CommandMessage::Remove(alias.to_owned())))
    };
    let buttons = row![row_tool(Icon::Pencil, EDIT, MUTED, send(CommandMessage::Edit(index))), remove].align_y(Alignment::Center);
    let under = if selected { style::SELECTED } else { style::HOVER };
    let buttons = container(buttons).padding([0, 5]).height(LINE_HEIGHT - 2.0).align_y(Alignment::Center).style(move |_| container::background(under.color()));
    container(buttons).align_right(Length::Fill).center_y(LINE_HEIGHT).padding(iced::Padding { right: 4.0, ..iced::Padding::ZERO }).into()
}

fn line<'a>(palette: &Palette, found: &Found, position: usize) -> Element<'a, Message> {
    let selected = position == palette.selected;
    let picture = match (found.entry, found.tile.clone()) {
        (_, Some(tile)) => tile.view(tile_view::SIZE),
        (Entry::Action(action), None) => icon(action.icon(), SMALL, MUTED),
        _ => icon(Icon::Prompt, SMALL, MUTED),
    };
    let mono = matches!(found.entry, Entry::Command(_));
    let detail = marked(&found.detail, &palette.query, SMALL_TEXT_SIZE, FAINT, if mono { Font::MONOSPACE } else { Font::DEFAULT });
    let mut content = row![
        container(picture).center_x(tile_view::SIZE),
        container(marked(&found.title, &palette.query, TEXT_SIZE, BRIGHT, Font::DEFAULT)).width(TITLE_WIDTH).clip(true),
        container(detail).width(Length::Fill).clip(true),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .push(found.status.map(|status| mark(status, marks::SIZE)));
    if let Entry::Action(action) = found.entry
        && let Some(keys) = action.keys()
    {
        content = content.push(key(keys));
    }
    let base = button(content.height(Length::Fill)).padding([0, 10]).width(Length::Fill).height(LINE_HEIGHT).style(style::item(selected)).on_press(send(CommandMessage::Pick(found.entry)));
    let whole = match found.entry {
        Entry::Command(index) => {
            let buttons = || command_buttons(palette, index, &found.title, selected);
            // The chosen line shows its buttons to one who uses the keys, too.
            if selected { iced::widget::stack![base, buttons()].into() } else { hover(base, buttons()) }
        }
        _ => base.into(),
    };
    container(whole).id(line_id(position)).into()
}

fn list<'a>(palette: &Palette, found: &[Found]) -> Element<'a, Message> {
    if found.is_empty() {
        return container(text("Nothing matches.").size(SMALL_TEXT_SIZE).color(FAINT)).padding([14, 18]).into();
    }
    let mut lines = column![];
    let mut group = "";
    for (position, item) in found.iter().enumerate() {
        if item.entry.group() != group {
            group = item.entry.group();
            let heading = container(text(group).size(SMALL_TEXT_SIZE).color(FAINT)).height(HEADING_HEIGHT).padding(iced::Padding { top: 9.0, left: 10.0, ..iced::Padding::ZERO });
            lines = lines.push(heading);
        }
        lines = lines.push(line(palette, item, position));
    }
    let lines = lines.padding(iced::Padding { left: 8.0, right: 8.0, bottom: 8.0, ..iced::Padding::ZERO });
    container(style::scroll(lines).id(list_id()).height(Length::Shrink)).max_height(LIST_HEIGHT).into()
}

/// The field has no frame of its own: it is the window's first line.
fn query_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style { background: iced::Color::TRANSPARENT.into(), border: iced::Border::default(), ..style::input(theme, status) }
}

fn editor_view(editor: &Editor) -> Element<'_, Message> {
    let alias = field("one word", &editor.alias).id(alias_input_id()).on_input(|value| send(CommandMessage::Alias(value)));
    let command = field("cargo test", &editor.command).font(Font::MONOSPACE).on_input(|value| send(CommandMessage::Command(value)));
    let body = column![
        title(if editor.former.is_some() { "Edit command" } else { "New command" }, ""),
        named("Alias", alias),
        named("Command", command),
    ];
    let note = note(editor.error.as_deref(), "The alias of another command replaces that one.");
    let buttons = row![quiet("Back", send(CommandMessage::Back)), main("Save", send(CommandMessage::Save))];
    parts(body, footer(note, buttons))
}

pub fn commands_dialog<'a>(palette: &'a Palette, library: &[SavedCommand], found: &[Found]) -> Element<'a, Message> {
    if let Some(editor) = &palette.editor {
        return modal(editor_view(editor), WIDTH);
    }
    let query = text_input("Find a command, a terminal or an action", &palette.query)
        .id(query_input_id())
        .size(QUERY_SIZE)
        .padding([12, 0])
        .style(query_style)
        .on_input(|query| send(CommandMessage::Query(query)));
    let head = row![icon(Icon::Search, 16.0, MUTED), query, key("Esc")].spacing(12).align_y(Alignment::Center).padding([4, 18]);
    let on_command = found.get(palette.selected).is_some_and(|found| matches!(found.entry, Entry::Command(_)));
    let mut hints = row![].spacing(16).align_y(Alignment::Center);
    if on_command {
        hints = hints.push(key_hint("Enter", "Paste")).push(key_hint("Ctrl+Enter", "Paste and run"));
    } else {
        hints = hints.push(key_hint("Enter", "Open"));
    }
    hints = hints.push(key_hint("↑ ↓", "Choose"));
    if library.is_empty() {
        hints = hints.push(hint("Save the commands you use often."));
    }
    let new = row![icon(Icon::Plus, SMALL, style::TEXT), text("New command").size(SMALL_TEXT_SIZE)].spacing(6).align_y(Alignment::Center);
    let new = button(new).padding([6, 10]).style(style::raised).on_press(send(CommandMessage::New));
    let bottom = footer(hints.into(), row![new]);
    modal(column![head, style::stripe(1.0, LINE), list(palette, found), style::stripe(1.0, LINE), bottom].into(), WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_searched_for_is_picked_out() {
        assert_eq!(around("Cargo Test --quick", "test"), Some(("Cargo ", "Test", " --quick")));
        assert_eq!(around("запуск Тестов", "тест"), Some(("запуск ", "Тест", "ов")));
        assert_eq!(around("cargo", ""), None);
        assert_eq!(around("cargo", "npm"), None);
        // Its small form is longer, so places in it say nothing about the text itself.
        assert_eq!(around("İstanbul test", "test"), None);
    }
}

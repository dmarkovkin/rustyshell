//! The forms in the sidebar that add a workspace or an SSH bookmark.

use std::path::{Path, PathBuf};

use iced::widget::{Id, button, column, container, row, text, text_input};
use iced::{Alignment, Element, Length};

use super::forms::{key_label, ssh_folder};
use super::icons::{Icon, row_button};
use super::sidebar::short_path;

use super::style::{self, ERROR, FAINT, LINE, MUTED, PANEL, SMALL_TEXT_SIZE, TEXT_SIZE, isolation_color};
use super::{AddForm, Message, SshForm};
use crate::sandbox::Isolation;

pub fn path_input_id() -> Id {
    Id::new("workspace-path")
}

pub fn ssh_input_id() -> Id {
    Id::new("ssh-target")
}

fn form_level(level: Isolation, selected: Isolation) -> Element<'static, Message> {
    let chosen = level == selected;
    let color = if chosen { isolation_color(level) } else { MUTED };
    button(text(level.label()).size(SMALL_TEXT_SIZE).color(color).center())
        .padding([4, 2])
        .width(Length::Fill)
        .style(style::choice(chosen))
        .on_press(Message::FormIsolation(level))
        .into()
}

/// A suggested folder by its own name: the folder it is in is what was typed.
fn suggestion(path: &str, selected: bool) -> Element<'_, Message> {
    let name = path.trim_end_matches(['/', '\\']);
    let name = &path[name.rfind(['/', '\\']).map_or(0, |at| at + 1)..];
    button(text(name).size(SMALL_TEXT_SIZE).wrapping(text::Wrapping::None))
        .padding([2, 6])
        .width(Length::Fill)
        .style(style::item(selected))
        .on_press(Message::PickSuggestion(path.to_owned()))
        .into()
}

/// The suggested folders under the form, in a box of their own, with the keys that work them.
fn suggestions(form: &AddForm) -> Element<'_, Message> {
    let items = form.suggestions.iter().enumerate().map(|(index, path)| suggestion(path, index == form.selected));
    let hint = text("Tab completes · ↑↓ choose").size(SMALL_TEXT_SIZE).color(FAINT);
    let list = column(items).push(container(hint).padding([2, 6])).spacing(1);
    container(list).padding(2).width(Length::Fill).style(style::card(PANEL, LINE)).into()
}

fn form_actions<'a>(submit: Message) -> Element<'a, Message> {
    row![
        button(text("cancel").size(SMALL_TEXT_SIZE)).padding([4, 8]).width(Length::Fill).style(style::plain).on_press(Message::Escape),
        button(text("create").size(SMALL_TEXT_SIZE)).padding([4, 8]).style(style::plain).on_press(submit),
    ]
    .into()
}

pub fn add_form(form: &AddForm) -> Element<'_, Message> {
    let input = text_input("folder path", &form.path)
        .id(path_input_id())
        .size(TEXT_SIZE)
        .padding(5)
        .style(style::input)
        .on_input(Message::PathChanged)
        .on_submit(Message::SubmitWorkspace);
    let browse = button(text("…").size(TEXT_SIZE)).padding([5, 8]).style(style::plain).on_press(Message::BrowseFolder);
    let mut items = column![].spacing(4);
    // One level needs no choice.
    if Isolation::available().len() > 1 {
        let levels = row(Isolation::available().iter().map(|level| form_level(*level, form.isolation))).spacing(1);
        items = items.push(levels).push(text(form.isolation.summary()).size(SMALL_TEXT_SIZE).color(FAINT));
    }
    // Everything that comes and goes sits below the input and the buttons, which therefore stay
    // in place while the suggestions change.
    items = items.push(row![input, browse]).push(form_actions(Message::SubmitWorkspace));
    if let Some(error) = &form.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    if !form.suggestions.is_empty() {
        items = items.push(suggestions(form));
    }
    container(items).padding(iced::Padding { bottom: 12.0, ..iced::Padding::ZERO }).into()
}

/// The folders the keys come from: `~/.ssh`, which is always there, and those the user added.
fn key_folders<'a>(form: &'a SshForm, folders: &'a [PathBuf]) -> Element<'a, Message> {
    let line = |folder: &Path, removable: bool| {
        let name = container(text(short_path(folder)).size(SMALL_TEXT_SIZE).color(MUTED).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill);
        let mut line = row![name].align_y(Alignment::Center);
        if removable {
            line = line.push(row_button(Icon::Close, FAINT, Message::RemoveSshFolder(folder.to_path_buf())));
        }
        line
    };
    let mut items = column![text("Key folders").size(SMALL_TEXT_SIZE).color(FAINT)].spacing(2);
    if let Some(standard) = ssh_folder() {
        items = items.push(line(&standard, false));
    }
    for folder in folders {
        items = items.push(line(folder, true));
    }
    let input = text_input("another folder with keys", &form.folder)
        .size(SMALL_TEXT_SIZE)
        .padding(4)
        .style(style::input)
        .on_input(Message::SshFolderChanged)
        .on_submit(Message::AddSshFolder);
    let browse = button(text("…").size(SMALL_TEXT_SIZE)).padding([4, 8]).style(style::plain).on_press(Message::BrowseSshFolder);
    let add = row_button(Icon::Plus, MUTED, Message::AddSshFolder);
    items = items.push(row![input, browse, add].spacing(2).align_y(Alignment::Center));
    if let Some(error) = &form.folder_error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    items.into()
}

pub fn ssh_form<'a>(form: &'a SshForm, folders: &'a [PathBuf]) -> Element<'a, Message> {
    let input = text_input("user@host:port", &form.target)
        .id(ssh_input_id())
        .size(TEXT_SIZE)
        .padding(5)
        .style(style::input)
        .on_input(Message::SshTargetChanged)
        .on_submit(Message::SubmitSsh);
    let hint = text("Passwords are never saved.").size(SMALL_TEXT_SIZE).color(FAINT);
    let mut items = column![input].spacing(4);
    // A key with a name of its own is not tried unless chosen here.
    if !form.keys.is_empty() {
        let choice = |label: String, key: Option<PathBuf>| {
            let chosen = form.key == key;
            button(text(label).size(SMALL_TEXT_SIZE)).padding([3, 8]).style(style::choice(chosen)).on_press(Message::SshKey(key))
        };
        let mut keys = row![choice("any key".to_owned(), None)].spacing(2);
        for key in &form.keys {
            keys = keys.push(choice(key_label(key), Some(key.clone())));
        }
        items = items.push(text("Sign in with").size(SMALL_TEXT_SIZE).color(FAINT)).push(keys.wrap());
    }
    items = items.push(key_folders(form, folders));
    items = items.push(hint);
    if let Some(error) = &form.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    container(items.push(form_actions(Message::SubmitSsh))).padding(iced::Padding { bottom: 12.0, ..iced::Padding::ZERO }).into()
}

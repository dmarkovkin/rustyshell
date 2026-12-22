//! Draws the settings window.

use std::path::{Path, PathBuf};

use iced::widget::{button, column, container, row, text, text_input};
use iced::{Alignment, Element, Font, Length};

use super::Message;
use super::modal::modal;
use super::settings::{SettingsDialog, SettingsMessage};
use super::icons::{Icon, row_button};
use super::style::{self, BRIGHT, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE};
use crate::sandbox::Isolation;
use crate::shells::ShellCommand;
use crate::terminal::palette::ColorScheme;

const WIDTH: f32 = 620.0;
const FONT_LIST_HEIGHT: f32 = 150.0;
const MAX_HEIGHT: f32 = 560.0;

/// This program and its version, from `Cargo.toml`.
pub const VERSION: &str = concat!("rustyshell ", env!("CARGO_PKG_VERSION"));

/// What the window shows besides its own state.
pub struct Current<'a> {
    pub shell: Option<&'a ShellCommand>,
    pub font_family: Option<&'a str>,
    pub font_size: f32,
    pub colors: ColorScheme,
    pub read_only: &'a [PathBuf],
    pub claude_usage: bool,
    pub folder_programs: &'a [crate::opener::FolderProgram],
    pub own_frame: bool,
}

fn send(message: SettingsMessage) -> Message {
    Message::Settings(message)
}

fn section<'a>(title: &'a str, hint: &'a str) -> Element<'a, Message> {
    column![text(title).size(TEXT_SIZE).color(BRIGHT), text(hint).size(SMALL_TEXT_SIZE).color(FAINT)].spacing(2).into()
}

fn option<'a>(label: String, chosen: bool, message: SettingsMessage) -> Element<'a, Message> {
    button(text(label).size(SMALL_TEXT_SIZE)).padding([4, 10]).style(style::choice(chosen)).on_press(send(message)).into()
}

fn shell_section<'a>(dialog: &'a SettingsDialog, current: &Current<'_>) -> Element<'a, Message> {
    let mut choices = vec![option("System default".to_owned(), current.shell.is_none(), SettingsMessage::Shell(None))];
    choices.extend(dialog.shells.iter().map(|shell| {
        option(shell.name.clone(), current.shell == Some(&shell.command), SettingsMessage::Shell(Some(shell.command.clone())))
    }));
    let custom = text_input("program and arguments", &dialog.custom)
        .size(TEXT_SIZE)
        .padding(6)
        .font(Font::MONOSPACE)
        .style(style::input)
        .on_input(|value| send(SettingsMessage::Custom(value)))
        .on_submit(send(SettingsMessage::UseCustom));
    let apply = button(text("use").size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(send(SettingsMessage::UseCustom));
    column![
        section("Shell", "New terminals start with it; open ones keep theirs. Pull and commit return to it."),
        row(choices).spacing(4).wrap(),
        row![custom, apply].spacing(4).align_y(Alignment::Center),
    ]
    .spacing(8)
    .into()
}

fn font_section<'a>(dialog: &'a SettingsDialog, current: &Current<'_>) -> Element<'a, Message> {
    // Each name in its own face would keep every font name for good, as iced does.
    let family = |label: String, value: Option<String>, chosen: bool| {
        button(text(label).size(TEXT_SIZE))
            .padding([3, 8])
            .width(Length::Fill)
            .style(style::item(chosen))
            .on_press(send(SettingsMessage::Font(value)))
    };
    let mut list = column![family("System monospace".to_owned(), None, current.font_family.is_none())].spacing(1);
    for name in &dialog.fonts {
        list = list.push(family(name.clone(), Some(name.clone()), current.font_family == Some(name.as_str())));
    }
    let size = current.font_size;
    let step = |label: &'static str, value: f32| button(text(label).size(TEXT_SIZE)).padding([3, 10]).style(style::plain).on_press(send(SettingsMessage::FontSize(value)));
    let sizes = row![
        text("Size").size(SMALL_TEXT_SIZE).color(MUTED),
        step("−", size - 1.0),
        text(format!("{size:.0}")).size(TEXT_SIZE).color(TEXT),
        step("+", size + 1.0),
        text("Ctrl+Shift+Plus and Minus change it too.").size(SMALL_TEXT_SIZE).color(FAINT),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    column![
        section("Font", "For terminals and file previews."),
        container(style::scroll(list)).height(FONT_LIST_HEIGHT).style(style::card(style::PANEL, style::LINE)).padding(4),
        sizes,
    ]
    .spacing(8)
    .into()
}

fn colors_section<'a>(current: &Current<'_>) -> Element<'a, Message> {
    let choices = ColorScheme::ALL.iter().map(|scheme| option(scheme.label().to_owned(), current.colors == *scheme, SettingsMessage::Colors(*scheme)));
    column![
        section("Colors", "The base colors programs such as mc draw with. Bold text in a base color is drawn bright."),
        row(choices).spacing(4),
    ]
    .spacing(8)
    .into()
}

fn frame_section<'a>(current: &Current<'_>) -> Element<'a, Message> {
    let choice = |label: &str, own: bool| option(label.to_owned(), current.own_frame == own, SettingsMessage::OwnFrame(own));
    column![
        section(
            "Window frame",
            "Built in, the window's buttons sit at the end of the top bar and its title moves the window; \
             a double click there maximizes it. The system's frame adds its own title bar.",
        ),
        row![choice("system", false), choice("built in", true)].spacing(4),
    ]
    .spacing(8)
    .into()
}

fn path_row(path: &Path) -> Element<'_, Message> {
    let remove = row_button(Icon::Minus, FAINT, send(SettingsMessage::RemovePath(path.to_path_buf())));
    row![container(text(path.display().to_string()).size(SMALL_TEXT_SIZE).font(Font::MONOSPACE).color(MUTED)).width(Length::Fill), remove]
        .align_y(Alignment::Center)
        .into()
}

fn sandbox_section<'a>(dialog: &'a SettingsDialog, current: &Current<'a>) -> Element<'a, Message> {
    let list = column(current.read_only.iter().map(|path| path_row(path))).spacing(2);
    let input = text_input("/opt/agent or ~/.local/bin/tool", &dialog.path)
        .size(TEXT_SIZE)
        .padding(6)
        .font(Font::MONOSPACE)
        .style(style::input)
        .on_input(|value| send(SettingsMessage::Path(value)))
        .on_submit(send(SettingsMessage::AddPath));
    let browse = button(text("…").size(TEXT_SIZE)).padding([6, 10]).style(style::plain).on_press(send(SettingsMessage::BrowsePath));
    let add = button(text("add").size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(send(SettingsMessage::AddPath));
    column![
        section("Read-only in sandboxes", "Every sandbox can read these, for tools installed in your home. Do not list credentials. New terminals see changes."),
        list,
        row![input, browse, add].spacing(4).align_y(Alignment::Center),
    ]
    .spacing(8)
    .into()
}

fn claude_section<'a>(current: &Current<'_>) -> Element<'a, Message> {
    let choice = |label: &str, on: bool| option(label.to_owned(), current.claude_usage == on, SettingsMessage::ClaudeUsage(on));
    column![
        section(
            "Claude Code usage",
            "The bottom of the sidebar shows the subscription's limits, with the context of the Claude Code in the shown \
             terminal on hover, and a terminal is pointed out while its Claude Code waits for your answer. For that its settings get \
             a status line command and hooks, here and in the sandboxes; a status line and hooks you set yourself stay.",
        ),
        row![choice("off", false), choice("on", true)].spacing(4),
    ]
    .spacing(8)
    .into()
}

fn programs_section<'a>(dialog: &'a SettingsDialog, current: &Current<'a>) -> Element<'a, Message> {
    let line = |(index, program): (usize, &crate::opener::FolderProgram)| -> Element<'a, Message> {
        let remove = row_button(Icon::Minus, FAINT, send(SettingsMessage::RemoveProgram(index)));
        row![
            container(text(program.name.clone()).size(SMALL_TEXT_SIZE).color(TEXT)).width(120),
            container(text(program.command.to_line()).size(SMALL_TEXT_SIZE).font(Font::MONOSPACE).color(MUTED)).width(Length::Fill),
            remove,
        ]
        .align_y(Alignment::Center)
        .into()
    };
    let input = text_input("Zed = zed", &dialog.program)
        .size(TEXT_SIZE)
        .padding(6)
        .font(Font::MONOSPACE)
        .style(style::input)
        .on_input(|value| send(SettingsMessage::Program(value)))
        .on_submit(send(SettingsMessage::AddProgram));
    let add = button(text("add").size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(send(SettingsMessage::AddProgram));
    column![
        section(
            "Open folders in",
            "The code icon of the file panel opens the folder clicked last, or the workspace's, in one of these: \
             name = program and arguments, the folder comes last. They run outside any sandbox.",
        ),
        column(current.folder_programs.iter().enumerate().map(line)).spacing(2),
        row![input, add].spacing(4).align_y(Alignment::Center),
    ]
    .spacing(8)
    .into()
}

pub fn settings_dialog<'a>(dialog: &'a SettingsDialog, current: Current<'a>) -> Element<'a, Message> {
    let close = row_button(Icon::Close, MUTED, Message::Escape);
    let title = row![
        text("Settings").size(TEXT_SIZE).color(TEXT),
        container(text(VERSION).size(SMALL_TEXT_SIZE).color(FAINT)).width(Length::Fill),
        close,
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let mut body = column![shell_section(dialog, &current), font_section(dialog, &current), colors_section(&current), frame_section(&current), programs_section(dialog, &current), claude_section(&current)].spacing(18);
    // Sandboxes exist only where they can run.
    if Isolation::available().len() > 1 {
        body = body.push(sandbox_section(dialog, &current));
    }
    let mut items = column![title].spacing(12);
    if let Some(error) = &dialog.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    let content = items.push(style::scroll(body.padding(iced::Padding { right: 12.0, ..Default::default() })).height(Length::Shrink));
    modal(container(content).max_height(MAX_HEIGHT).into(), WIDTH)
}

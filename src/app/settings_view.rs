//! Draws the settings window: its sections on the left, the chosen one on the right.

use std::path::{Path, PathBuf};

use iced::border::Radius;
use iced::widget::{Column, button, column, container, pick_list, row, space, text};
use iced::{Alignment, Border, Element, Font, Length};

use super::Message;
use super::color_picker::{Part, color_button, part_name, picker_view, unread};
use super::icons::{Icon, icon, row_button};
use super::modal::{beside, choice, error, field, heading, hint, modal_in_the_middle, side, title};
use super::settings::{Section, SettingsDialog, SettingsMessage};
use super::style::{self, ACCENT, BASE, BRIGHT, CONTROL_RADIUS, DIM, FAINT, GREEN, LINE, MUTED, PANEL, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE, WINDOW, YELLOW};
use crate::look::{LookColors, Paint, Shade, Theme};
use crate::shells::ShellCommand;
use crate::terminal::palette::{self, ColorScheme};

const WIDTH: f32 = 800.0;
/// The first page fits without scrolling, and the whole fits a new window.
const HEIGHT: f32 = 590.0;
const NAVIGATION_WIDTH: f32 = 176.0;
const TILE_HEIGHT: f32 = 66.0;
const CONTROL_WIDTH: f32 = 210.0;
const FONT_LIST_HEIGHT: f32 = 230.0;
pub const DEFAULT_FONT: &str = "System monospace";

/// This program and its version, from `Cargo.toml`.
pub const VERSION: &str = concat!("rustyshell ", env!("CARGO_PKG_VERSION"));

/// What the window shows besides its own state.
pub struct Current<'a> {
    pub shell: Option<&'a ShellCommand>,
    pub theme: Theme,
    pub font: Font,
    pub font_family: Option<&'a str>,
    pub font_size: f32,
    pub colors: ColorScheme,
    pub own_colors: LookColors,
    /// The desktop prefers a light look, as far as was asked.
    pub desktop_light: bool,
    pub read_only: &'a [PathBuf],
    pub claude_usage: bool,
    pub folder_programs: &'a [crate::opener::FolderProgram],
    pub own_frame: bool,
}

fn send(message: SettingsMessage) -> Message {
    Message::Settings(message)
}

fn option<'a>(label: String, chosen: bool, message: SettingsMessage) -> Element<'a, Message> {
    choice(label, chosen, send(message))
}

/// A few choices of which one holds.
fn segments<'a>(choices: impl IntoIterator<Item = Element<'a, Message>>) -> Element<'a, Message> {
    style::segments(row(choices).spacing(2))
}

/// A setting on a line of its own: its name and what it does on the left, the control on the right.
fn setting<'a>(name: &'a str, does: &'a str, control: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let words = column![text(name).size(TEXT_SIZE).color(BRIGHT), hint(does)].spacing(2).width(Length::Fill);
    let line = row![words, control.into()].spacing(16).align_y(Alignment::Center).padding([9, 0]);
    column![style::stripe(1.0, LINE), line].into()
}

/// A small picture of the window as `paint` draws it.
fn miniature<'a>(paint: Paint, radius: Radius) -> Element<'a, Message> {
    let bar = move |shade: Shade, width: Length| {
        let color = paint.color(shade);
        container(space()).width(width).height(4).style(move |_| container::Style { border: Border { radius: 2.0.into(), ..Border::default() }, ..container::background(color) })
    };
    let list = column![bar(ACCENT, Length::Fill), bar(DIM, Length::Fill), bar(DIM, Length::Fill)].spacing(4).width(Length::FillPortion(3)).padding([4, 0]);
    let part = move |shade, width: u16, rest: u16| row![bar(shade, Length::FillPortion(width)), space().width(Length::FillPortion(rest))];
    let lines = column![part(GREEN, 7, 3), part(MUTED, 9, 1), part(YELLOW, 5, 5)].spacing(5);
    let card = container(lines).width(Length::FillPortion(7)).height(Length::Fill).padding([8, 6]).style(move |_| container::Style {
        border: Border { radius: 4.0.into(), ..Border::default() },
        ..container::background(paint.color(BASE))
    });
    container(row![list, card].spacing(4)).width(Length::Fill).height(Length::Fill).padding(6).style(move |_| container::Style {
        border: Border { radius, ..Border::default() },
        ..container::background(paint.color(WINDOW))
    }).into()
}

fn tile<'a>(theme: Theme, chosen: bool, own: &LookColors) -> Element<'a, Message> {
    // Inside the outline, whose corners are rounder.
    const ROUND: f32 = CONTROL_RADIUS - 2.0;
    let paint = |light: bool| {
        let look = theme.look(light);
        Paint::new(look, own.of(look))
    };
    let pictures = match theme {
        Theme::System => row![miniature(paint(false), Radius::default().left(ROUND)), miniature(paint(true), Radius::default().right(ROUND))],
        _ => row![miniature(paint(false), ROUND.into())],
    };
    let border = if chosen { ACCENT } else { LINE };
    let picture = container(pictures).width(Length::Fill).height(TILE_HEIGHT).padding(2).style(move |_| container::Style {
        border: Border { color: border.into(), width: 2.0, radius: CONTROL_RADIUS.into() },
        ..container::Style::default()
    });
    let mut name = row![].spacing(5).align_y(Alignment::Center);
    if chosen {
        name = name.push(icon(Icon::Check, 11.0, ACCENT));
    }
    let name = name.push(text(theme.label()).size(SMALL_TEXT_SIZE));
    button(column![picture, name].spacing(6)).padding(0).width(Length::Fill).style(style::tile(chosen)).on_press(send(SettingsMessage::Theme(theme))).into()
}

/// A few lines as a terminal shows them, in the chosen font, size and colors.
fn sample<'a>(current: &Current<'_>) -> Element<'a, Message> {
    let word = |words: &'static str, color: usize| {
        let color = palette::default_color(color, current.colors);
        text(words).size(current.font_size).font(current.font).color(iced::Color::from_rgb8(color.r, color.g, color.b)).wrapping(text::Wrapping::None)
    };
    const GREEN: usize = 2;
    const YELLOW: usize = 3;
    const RED: usize = 1;
    const FOLDER: usize = 12;
    const PLAIN: usize = alacritty_terminal::vte::ansi::NamedColor::Foreground as usize;
    let lines = column![
        row![word("~/code ", FOLDER), word("main ", YELLOW), word("$ ls && cargo test", PLAIN)],
        row![word("assets  src  ", FOLDER), word("Cargo.toml  README.md", PLAIN)],
        row![word("12 passed", GREEN), word(", ", PLAIN), word("1 failed", RED)],
    ];
    container(lines).width(Length::Fill).padding([10, 12]).clip(true).style(style::card(BASE, LINE)).into()
}

fn appearance<'a>(dialog: &'a SettingsDialog, current: &Current<'a>) -> Column<'a, Message> {
    let tiles = row(Theme::ALL.map(|theme| tile(theme, current.theme == theme, &current.own_colors))).spacing(12);
    let chosen = current.font_family.unwrap_or(DEFAULT_FONT).to_owned();
    let fonts = pick_list(dialog.fonts.as_slice(), Some(chosen), |name| send(SettingsMessage::Font((name != DEFAULT_FONT).then_some(name))))
        .width(CONTROL_WIDTH)
        .menu_height(FONT_LIST_HEIGHT)
        .text_size(SMALL_TEXT_SIZE)
        .padding([6, 10])
        .style(style::dropdown)
        .menu_style(style::dropdown_menu);
    let size = current.font_size;
    let step = |kind, value: f32| row_button(kind, MUTED, send(SettingsMessage::FontSize(value)));
    let sizes = row![
        step(Icon::Minus, size - 1.0),
        container(text(format!("{size:.0}")).size(TEXT_SIZE).color(BRIGHT)).center_x(28),
        step(Icon::Plus, size + 1.0),
    ]
    .align_y(Alignment::Center);
    let sizes = container(sizes).padding(1).style(style::card(PANEL, LINE));
    let colors = segments(ColorScheme::ALL.map(|scheme| option(scheme.label().to_owned(), current.colors == scheme, SettingsMessage::Colors(scheme))));
    let frame = |label: &str, own: bool| option(label.to_owned(), current.own_frame == own, SettingsMessage::OwnFrame(own));
    let look = current.theme.look(current.desktop_light);
    let own = current.own_colors.of(look);
    let paint = Paint::new(look, own);
    let picker = |part: Part| dialog.picker.as_ref().filter(|picker| picker.part == part);
    let color = |part: Part| color_button(part, paint, picker(part).is_some());
    // The picker opens below its line.
    let below = |part: Part| picker(part).map(|picker| container(picker_view(picker, own, paint)).padding(iced::Padding { bottom: 10.0, ..iced::Padding::ZERO }));
    column![
        tiles,
        column![setting(part_name(Part::Background), "Of the whole window, terminals and files; each theme keeps its own", color(Part::Background))]
            .push(below(Part::Background))
            .push(setting(part_name(Part::Text), "Quieter text follows it", color(Part::Text)))
            .push(unread(own, paint))
            .push(below(Part::Text))
            .push(setting("Font", "For terminals and file previews", fonts))
            .push(setting("Text size", "Ctrl+Shift+Plus and Minus change it too", sizes))
            .push(setting("Terminal colors", "The base colors programs such as mc draw with", colors))
            .push(setting("Window frame", "Built in puts the window's buttons in the top bar", segments([frame("Built in", true), frame("System", false)]))),
        sample(current),
    ]
    .spacing(14)
}

fn shell<'a>(dialog: &'a SettingsDialog, current: &Current<'_>) -> Column<'a, Message> {
    let mut choices = vec![option("System default".to_owned(), current.shell.is_none(), SettingsMessage::Shell(None))];
    choices.extend(dialog.shells.iter().map(|shell| {
        option(shell.name.clone(), current.shell == Some(&shell.command), SettingsMessage::Shell(Some(shell.command.clone())))
    }));
    let custom = field("program and arguments", &dialog.custom)
        .font(Font::MONOSPACE)
        .on_input(|value| send(SettingsMessage::Custom(value)))
        .on_submit(send(SettingsMessage::UseCustom));
    column![
        hint("New terminals start with it; open ones keep theirs. Pull and commit return to it."),
        style::segments(row(choices).spacing(2).wrap()),
        beside(custom, [side("Use", send(SettingsMessage::UseCustom))]),
    ]
    .spacing(10)
}

fn path_row(path: &Path) -> Element<'_, Message> {
    let remove = row_button(Icon::Minus, FAINT, send(SettingsMessage::RemovePath(path.to_path_buf())));
    row![container(text(path.display().to_string()).size(SMALL_TEXT_SIZE).font(Font::MONOSPACE).color(MUTED)).width(Length::Fill), remove]
        .align_y(Alignment::Center)
        .into()
}

fn sandboxes<'a>(dialog: &'a SettingsDialog, current: &Current<'a>) -> Column<'a, Message> {
    let list = column(current.read_only.iter().map(|path| path_row(path))).spacing(2);
    let input = field("/opt/agent or ~/.local/bin/tool", &dialog.path)
        .font(Font::MONOSPACE)
        .on_input(|value| send(SettingsMessage::Path(value)))
        .on_submit(send(SettingsMessage::AddPath));
    column![
        text("Read-only folders").size(TEXT_SIZE).color(BRIGHT),
        hint("Every sandbox can read these, for tools installed in your home. Do not list credentials. New terminals see changes."),
        list,
        beside(input, [side("Browse…", send(SettingsMessage::BrowsePath)), side("Add", send(SettingsMessage::AddPath))]),
    ]
    .spacing(8)
}

fn editors<'a>(dialog: &'a SettingsDialog, current: &Current<'a>) -> Column<'a, Message> {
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
    let input = field("Zed = zed", &dialog.program)
        .font(Font::MONOSPACE)
        .on_input(|value| send(SettingsMessage::Program(value)))
        .on_submit(send(SettingsMessage::AddProgram));
    column![
        hint(
            "The code icon of the file panel opens the folder clicked last, or the workspace's, in one of these: \
             name = program and arguments, the folder comes last. They run outside any sandbox.",
        ),
        column(current.folder_programs.iter().enumerate().map(line)).spacing(2),
        beside(input, [side("Add", send(SettingsMessage::AddProgram))]),
    ]
    .spacing(10)
}

fn claude<'a>(current: &Current<'_>) -> Column<'a, Message> {
    let choice = |label: &str, on: bool| option(label.to_owned(), current.claude_usage == on, SettingsMessage::ClaudeUsage(on));
    column![
        setting("Usage limits and questions", "At the bottom and at the top of the sidebar", segments([choice("On", true), choice("Off", false)])),
        hint(
            "The bottom of the sidebar shows the subscription's limits, with the context of the Claude Code in the shown \
             terminal on hover, and a terminal is pointed out while its Claude Code waits for your answer.",
        ),
        hint(
            "For that its settings get a status line command and hooks, here and in the sandboxes; a status line and \
             hooks you set yourself stay.",
        ),
    ]
    .spacing(10)
}

fn navigation<'a>(chosen: Section) -> Element<'a, Message> {
    let entry = |section: Section| {
        let color = if section == chosen { ACCENT } else { MUTED };
        let line = row![icon(section.icon(), 14.0, color), text(section.label()).size(TEXT_SIZE)].spacing(9).align_y(Alignment::Center);
        button(line).padding([7, 10]).width(Length::Fill).style(style::item(section == chosen)).on_press(send(SettingsMessage::Show(section))).into()
    };
    let title = container(heading("Settings")).padding(iced::Padding { left: 10.0, bottom: 10.0, ..iced::Padding::ZERO });
    let version = container(text(VERSION).size(SMALL_TEXT_SIZE).color(FAINT)).padding([0, 10]);
    let list = column![title, column(Section::shown().map(entry)).spacing(2), space().height(Length::Fill), version];
    // The window's round corners stay round.
    let radius = Radius { top_left: style::DIALOG_RADIUS - 1.0, bottom_left: style::DIALOG_RADIUS - 1.0, ..Radius::default() };
    container(list)
        .width(NAVIGATION_WIDTH)
        .height(Length::Fill)
        .padding([16, 8])
        .style(move |_| container::Style { border: Border { radius, ..Border::default() }, ..container::background(PANEL.color()) })
        .into()
}

pub fn settings_dialog<'a>(dialog: &'a SettingsDialog, current: Current<'a>) -> Element<'a, Message> {
    let title = title(dialog.section.label(), "");
    let body = match dialog.section {
        Section::Appearance => appearance(dialog, &current),
        Section::Shell => shell(dialog, &current),
        Section::Sandboxes => sandboxes(dialog, &current),
        Section::Editors => editors(dialog, &current),
        Section::ClaudeCode => claude(&current),
    };
    let mut content = column![container(title).padding(iced::Padding { right: 12.0, ..iced::Padding::ZERO })].spacing(12);
    if let Some(reason) = &dialog.error {
        content = content.push(error(reason.as_str()));
    }
    let content = content.push(style::scroll(body.padding(iced::Padding { right: 16.0, bottom: 16.0, ..iced::Padding::ZERO })).height(Length::Fill));
    let content = container(content).width(Length::Fill).padding(iced::Padding { top: 14.0, left: 22.0, right: 6.0, bottom: 0.0 });
    let line = container(space()).width(1).height(Length::Fill).style(|_| container::background(LINE.color()));
    modal_in_the_middle(container(row![navigation(dialog.section), line, content]).height(HEIGHT).into(), WIDTH)
}

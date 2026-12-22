//! The line over the terminal: which terminal is shown and where, the workspace's level and
//! branch, the buttons for the panels and dialogs, and the window's own buttons if it has them.

use iced::widget::{button, container, responsive, row, text, tooltip};
use iced::border::Radius;
use iced::{Alignment, Element, Font, Length, font};

use super::commands::CommandMessage;
use super::icons::{Icon, SMALL, icon, tip, tool, tool_id};
use super::level_menu::{Place, Popup};
use super::marks::{self, mark};
use super::popover::popover;
use super::shell_menu::{ShellItem, shell_menu};
use super::sidebar::short_path;
use super::tile_view::Tile;
use super::style::{self, ACCENT, BRIGHT, CHANGED, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT_SIZE, level_color};
use super::window_frame::{WindowState, controls, drag_area};
use super::{Message, Workspace};
use crate::look::Shade;
use crate::git::GitStatus;
use crate::ssh::SshBookmark;
use crate::tabs::Tabs;

pub const BAR_HEIGHT: f32 = 46.0;
/// The branch gives way to the title in a bar narrower than this.
const ROOM_FOR_BRANCH: f32 = 650.0;
/// A longer branch name is cut.
const BRANCH_WIDTH: f32 = 180.0;
const TILE: f32 = 22.0;
const NOTICE_WIDTH: f32 = 480.0;
pub const SEMIBOLD: Font = Font { weight: font::Weight::Semibold, ..Font::DEFAULT };
pub const SEARCH: &str = "Search commands, terminals and actions  Ctrl+Shift+P";
/// Names the buttons that open a terminal in the shown workspace.
pub const OPEN_TERMINAL: &str = "New terminal here  Ctrl+Shift+T";
pub const SHELLS: &str = "New terminal with another shell";
pub const ENVIRONMENT: &str = "Environment";
pub const FILES: &str = "Files and git  Ctrl+Shift+E";

/// What the bar shows.
#[derive(Clone, Copy)]
pub struct BarState<'a> {
    pub workspace: Option<&'a Workspace>,
    pub files_open: bool,
    /// What the level's button has open.
    pub popup: Option<Popup<'a>>,
    /// The shells for a new terminal, while their menu is open.
    pub shells: Option<&'a [ShellItem]>,
    /// Why something the user asked for did not happen.
    pub notice: Option<&'a str>,
    /// The window's state, when the application draws its frame: the bar then holds its buttons.
    pub frame: Option<&'a WindowState>,
}

fn plain_text<'a>(words: impl text::IntoFragment<'a>, size: f32, color: Shade) -> iced::widget::Text<'a> {
    text(words).size(size).color(color).wrapping(text::Wrapping::None)
}

/// The workspace and its shown terminal, with the shell and the folder, or what went wrong.
fn title<'a>(state: BarState<'a>) -> Element<'a, Message> {
    let mut line = row![].spacing(8).align_y(Alignment::Center);
    let tab = state.workspace.and_then(|workspace| workspace.tabs.as_ref()).map(Tabs::active);
    if let Some(workspace) = state.workspace {
        line = line.push(Tile::of(&workspace.record).view(TILE)).push(plain_text(workspace.record.name.as_str(), TEXT_SIZE, if tab.is_some() { MUTED } else { BRIGHT }));
    }
    if let Some(tab) = tab {
        line = line.push(plain_text("/", TEXT_SIZE, FAINT)).push(mark(tab.status(), marks::SIZE)).push(plain_text(tab.label(), TEXT_SIZE, BRIGHT).font(SEMIBOLD));
    }
    if let Some(notice) = state.notice {
        // The bar may be too short for the reason, which then shows whole on hover.
        let full = container(text(notice).size(SMALL_TEXT_SIZE).color(ERROR)).max_width(NOTICE_WIDTH).padding([6, 10]).style(style::card(style::PANEL, style::SURFACE));
        line = line.push(tooltip(plain_text(notice, SMALL_TEXT_SIZE, ERROR), full, tooltip::Position::Bottom).gap(6));
    } else if let Some(code) = tab.and_then(|tab| tab.failed) {
        line = line.push(plain_text(format!("ssh failed (exit code {code})"), SMALL_TEXT_SIZE, ERROR));
    } else if let (Some(workspace), Some(tab)) = (state.workspace, tab) {
        let record = &workspace.record;
        let place = record.ssh.as_ref().map_or_else(|| short_path(&record.directory), SshBookmark::label);
        let shell = (tab.label() != tab.shell).then(|| plain_text(tab.shell.as_str(), SMALL_TEXT_SIZE, FAINT));
        line = line.push(shell).push(plain_text(place, SMALL_TEXT_SIZE, FAINT));
    }
    container(line).clip(true).width(Length::Fill).height(Length::Fill).align_y(Alignment::Center).into()
}

/// Opens a terminal, and beside it the menu that opens one with another shell. A bookmark's
/// terminals run what the server gives them.
fn new_terminal<'a>(workspace: &Workspace, shells: Option<&'a [ShellItem]>) -> Element<'a, Message> {
    let part = |kind, size, padding: [u16; 2], radius: Radius, hint: &'a str, message| {
        let content = container(icon(kind, size, style::TEXT)).center_y(SMALL);
        let control = button(content).padding(padding).style(style::raised_part(radius)).on_press(message);
        container(tooltip(control, tip(text(hint)), tooltip::Position::Bottom).gap(4)).id(tool_id(hint))
    };
    let round = style::CONTROL_RADIUS;
    let menu = workspace.record.ssh.is_none();
    let corners = if menu { Radius::default().left(round) } else { round.into() };
    let mut parts = row![part(Icon::Plus, SMALL, [6, 9], corners, OPEN_TERMINAL, Message::NewTab)].spacing(1);
    if menu {
        parts = parts.push(part(Icon::Down, 10.0, [6, 7], Radius::default().right(round), SHELLS, Message::ToggleShellMenu));
    }
    popover(parts.into(), shells.map(shell_menu))
}

/// The workspace's level. A local one opens the menu that changes it.
fn level<'a>(workspace: &'a Workspace, popup: Option<Popup<'a>>) -> Element<'a, Message> {
    let record = &workspace.record;
    let remote = record.ssh.is_some();
    let label = if remote { "Remote" } else { record.isolation.label() };
    let mut content = row![icon(Icon::Shield, SMALL, level_color(record.isolation, remote)), text(label).size(SMALL_TEXT_SIZE)].spacing(6).align_y(Alignment::Center);
    if !remote {
        content = content.push(icon(Icon::Down, 10.0, MUTED));
    }
    let open = (!remote).then_some(Message::ToggleLevelMenu(record.id, Place::TopBar));
    let chip = button(content).padding([5, 9]).style(style::raised).on_press_maybe(open);
    popover(chip.into(), popup.map(Popup::view))
}

/// The branch with its counts. It opens the window that switches branches.
fn branch(status: &GitStatus) -> Element<'_, Message> {
    let name = container(plain_text(status.branch.as_str(), SMALL_TEXT_SIZE, style::TEXT)).max_width(BRANCH_WIDTH).clip(true);
    let mut line = row![icon(Icon::Branch, SMALL, ACCENT), name].spacing(6).align_y(Alignment::Center);
    if status.changed > 0 {
        line = line.push(text(format!("+{}", status.changed)).size(SMALL_TEXT_SIZE).color(CHANGED));
    }
    if let Some(distance) = distance(status) {
        line = line.push(text(distance).size(SMALL_TEXT_SIZE).color(MUTED));
    }
    button(line).padding([5, 9]).style(style::raised).on_press(Message::OpenBranches).into()
}

/// How far the branch is from its remote one, such as `↑2 ↓1`.
pub fn distance(status: &GitStatus) -> Option<String> {
    let part = |arrow: &str, count| (count > 0).then(|| format!("{arrow}{count}"));
    let parts: Vec<String> = [part("↑", status.ahead), part("↓", status.behind)].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn content<'a>(state: BarState<'a>, width: f32) -> Element<'a, Message> {
    let title = title(state);
    let title = match state.frame {
        Some(frame) => drag_area(frame, title),
        None => title,
    };
    let mut line = row![title].spacing(6).align_y(Alignment::Center);
    if let Some(workspace) = state.workspace {
        line = line.push(new_terminal(workspace, state.shells)).push(level(workspace, state.popup));
        if let Some(status) = workspace.git.as_ref().filter(|_| width >= ROOM_FOR_BRANCH) {
            line = line.push(branch(status));
        }
        line = line.push(style::separator());
        let mut tools = row![tool(Icon::Search, SEARCH, Message::Commands(CommandMessage::Open), false)].spacing(2);
        // A bookmark's terminal runs elsewhere, so local variables and files do not apply.
        if workspace.record.ssh.is_none() && workspace.tabs.is_some() {
            tools = tools
                .push(tool(Icon::Sliders, ENVIRONMENT, Message::OpenEnvDialog, false))
                .push(tool(Icon::Panel, FILES, Message::ToggleFiles, state.files_open));
        }
        line = line.push(tools);
    }
    if let Some(frame) = state.frame {
        line = line.push(style::separator()).push(controls(frame));
    }
    line.height(Length::Fill).into()
}

pub fn top_bar(state: BarState<'_>) -> Element<'_, Message> {
    container(responsive(move |size| content(state, size.width)))
        .width(Length::Fill)
        .height(BAR_HEIGHT)
        .padding(iced::Padding { left: 12.0, right: 6.0, ..iced::Padding::ZERO })
        .into()
}

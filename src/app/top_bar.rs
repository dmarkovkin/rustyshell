//! The line over the terminal: the button that opens another one, which terminal is shown, the
//! repository with its branch, the workspace's level, the buttons for the panels and dialogs, and
//! the window's own buttons if it has them.

use iced::widget::{Row, button, container, responsive, row, text, tooltip};
use iced::border::Radius;
use iced::{Alignment, Element, Font, Length, font};

use super::commands::CommandMessage;
use super::icons::{Icon, SMALL, icon, tip, tool, tool_id};
use super::level_menu::{Place, Popup};
use super::marks::{self, mark};
use super::popover::popover;
use super::ports_view::PortsMessage;
use super::shell_menu::{ShellItem, shell_menu};
use super::tile_view::Tile;
use super::style::{self, ACCENT, BRIGHT, CHANGED, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT_SIZE, level_color};
use super::window_frame::{WindowState, controls, drag_area};
use super::{Message, Workspace};
use crate::look::Shade;
use crate::git::GitStatus;
use crate::sandbox::Isolation;
use crate::tabs::Tabs;

pub const BAR_HEIGHT: f32 = 46.0;
/// In a bar narrower than these, one after another: the buttons give up their words for the
/// title, the branch its name, the level its button, which the sidebar's menu has too, and the
/// search and the variables theirs along with the numbers of commits. The window's own buttons must stay in reach.
const ROOM_FOR_WORDS: f32 = 700.0;
const ROOM_FOR_NAME: f32 = 640.0;
const ROOM_FOR_LEVEL: f32 = 560.0;
const ROOM_FOR_TOOLS: f32 = 500.0;
/// What the window's own buttons take of the bar.
const CONTROLS_WIDTH: f32 = 145.0;
/// A longer branch name is cut.
const BRANCH_WIDTH: f32 = 180.0;
const NARROW_BRANCH: f32 = 90.0;
const TILE: f32 = 22.0;
const NOTICE_WIDTH: f32 = 480.0;
pub const SEMIBOLD: Font = Font { weight: font::Weight::Semibold, ..Font::DEFAULT };
pub const SEARCH: &str = "Search commands, terminals and actions  Ctrl+Shift+P";
/// Names the buttons that open a terminal in the shown workspace.
pub const OPEN_TERMINAL: &str = "New terminal here  Ctrl+Shift+T";
pub const SHELLS: &str = "New terminal with another shell";
pub const BRANCHES: &str = "Branches: switch or create";
pub const PULL: &str = "Pull";
pub const PUSH: &str = "Push";
pub const ENVIRONMENT: &str = "Environment";
pub const FILES: &str = "Files and git  Ctrl+Shift+E";
pub const REMOTE_FILES: &str = "Files on the server  Ctrl+Shift+E";
pub const PORTS: &str = "Forwarded ports";
pub const RECONNECT: &str = "Reconnect";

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

/// The workspace and its shown terminal, or what went wrong.
fn title<'a>(state: BarState<'a>, narrow: bool) -> Element<'a, Message> {
    let mut line = row![].spacing(8).align_y(Alignment::Center);
    let tab = state.workspace.and_then(|workspace| workspace.tabs.as_ref()).map(Tabs::active);
    if let Some(workspace) = state.workspace {
        line = line.push(Tile::of(&workspace.record).view(TILE));
        if tab.is_none() || !narrow {
            line = line.push(plain_text(workspace.record.name.as_str(), TEXT_SIZE, if tab.is_some() { MUTED } else { BRIGHT }));
        }
    }
    if let Some(tab) = tab {
        line = line.push((!narrow).then(|| plain_text("/", TEXT_SIZE, FAINT))).push(mark(tab.status(), marks::SIZE)).push(tab.admin.then(|| icon(Icon::AdminShield, SMALL, MUTED))).push(plain_text(tab.label(), TEXT_SIZE, BRIGHT).font(SEMIBOLD));
    }
    if let Some(notice) = state.notice {
        // The bar may be too short for the reason, which then shows whole on hover.
        let full = container(text(notice).size(SMALL_TEXT_SIZE).color(ERROR)).max_width(NOTICE_WIDTH).padding([6, 10]).style(style::card(style::PANEL, style::SURFACE));
        line = line.push(tooltip(plain_text(notice, SMALL_TEXT_SIZE, ERROR), full, tooltip::Position::Bottom).gap(6));
    } else if let Some((tab, code)) = tab.and_then(|tab| Some((tab, tab.failed?))) {
        let program = if tab.adds_key { "ssh-add" } else { "ssh" };
        line = line.push(plain_text(format!("{program} failed (exit code {code})"), SMALL_TEXT_SIZE, ERROR));
    }
    container(line).clip(true).width(Length::Fill).height(Length::Fill).align_y(Alignment::Center).into()
}

/// Opens a terminal, and beside it the menu that opens one with another shell. A bookmark's
/// terminals run what the server gives them.
fn new_terminal<'a>(workspace: &Workspace, shells: Option<&'a [ShellItem]>) -> Element<'a, Message> {
    let part = |kind, size, color, padding: [u16; 2], radius: Radius, hint: &'a str, message| {
        let content = container(icon(kind, size, color)).center_y(SMALL);
        let control = button(content).padding(padding).style(style::soft_part(radius)).on_press(message);
        container(tooltip(control, tip(text(hint)), tooltip::Position::Bottom).gap(4)).id(tool_id(hint))
    };
    let round = style::CONTROL_RADIUS;
    let menu = workspace.record.ssh.is_none();
    let corners = if menu { Radius::default().left(round) } else { round.into() };
    let mut parts = row![part(Icon::Plus, SMALL, ACCENT, [6, 11], corners, OPEN_TERMINAL, Message::NewTab)].spacing(1);
    if menu {
        parts = parts.push(part(Icon::Down, 10.0, MUTED, [6, 7], Radius::default().right(round), SHELLS, Message::ToggleShellMenu));
    }
    popover(parts.into(), shells.map(shell_menu))
}

/// Connects again where `ssh` ended with an error.
fn reconnect<'a>(terminal: crate::terminal::TerminalId) -> Element<'a, Message> {
    let content = row![icon(Icon::Refresh, SMALL, ACCENT), plain_text(RECONNECT, SMALL_TEXT_SIZE, style::TEXT)].spacing(6).align_y(Alignment::Center);
    button(content).padding([5, 9]).style(style::raised).on_press(Message::Reconnect(terminal)).into()
}

/// The workspace's level. A local one opens the menu that changes it.
fn level<'a>(workspace: &'a Workspace, popup: Option<Popup<'a>>, narrow: bool) -> Element<'a, Message> {
    let record = &workspace.record;
    let remote = record.ssh.is_some();
    let label = if remote { "Remote" } else { record.isolation.label() };
    let mut content = row![icon(Icon::Shield, SMALL, level_color(record.isolation, remote))].push((!narrow).then(|| text(label).size(SMALL_TEXT_SIZE))).spacing(6).align_y(Alignment::Center);
    if !remote {
        content = content.push(icon(Icon::Down, 10.0, MUTED));
    }
    let open = (!remote).then_some(Message::ToggleLevelMenu(record.id, Place::TopBar));
    let chip = button(content).padding([5, 9]).style(style::raised).on_press_maybe(open);
    popover(chip.into(), popup.map(Popup::view))
}

/// The repository: the branch with the number of changes, which opens the window that switches
/// branches, and beside it the buttons that bring commits in and out, with how many wait.
fn repository<'a>(workspace: &Workspace, status: &'a GitStatus, width: f32) -> Element<'a, Message> {
    let part = |name: &'a str, hint: String, content: Row<'a, Message>, radius: Radius, message| {
        // As high as the level's button, with words or without.
        let content = container(content.spacing(6).align_y(Alignment::Center)).center_y(SMALL_TEXT_SIZE * 1.3);
        let control = button(content).padding([5, 9]).style(style::raised_part(radius)).on_press(message);
        container(tooltip(control, tip(text(hint)), tooltip::Position::Bottom).gap(4)).id(tool_id(name))
    };
    let count = |count: usize, color| (count > 0 && width >= ROOM_FOR_TOOLS).then(|| plain_text(count, SMALL_TEXT_SIZE, color).font(SEMIBOLD));
    let round = style::CONTROL_RADIUS;
    // An offline workspace has no network to pull over.
    let network = workspace.record.isolation != Isolation::Offline;
    let name = container(plain_text(status.branch.as_str(), SMALL_TEXT_SIZE, style::TEXT)).max_width(if width < ROOM_FOR_WORDS { NARROW_BRANCH } else { BRANCH_WIDTH }).clip(true);
    let changed = (status.changed > 0).then(|| plain_text(format!("+{}", status.changed), SMALL_TEXT_SIZE, CHANGED));
    let corners = if network { Radius::default().left(round) } else { round.into() };
    let mut branch = row![icon(Icon::Branch, SMALL, ACCENT)];
    let mut hint = BRANCHES.to_owned();
    if width < ROOM_FOR_NAME {
        hint = format!("{}  {hint}", status.branch);
    } else {
        branch = branch.push(name).push(changed);
    }
    let mut parts = row![part(BRANCHES, hint, branch, corners, Message::OpenBranches)].spacing(1);
    if network {
        let shade = |count| if count > 0 { style::TEXT } else { FAINT };
        let pull = row![icon(Icon::Pull, SMALL, shade(status.behind))].push(count(status.behind, ACCENT));
        let push = row![icon(Icon::Push, SMALL, shade(status.ahead))].push(count(status.ahead, ACCENT));
        parts = parts
            .push(part(PULL, commits(PULL, status.behind), pull, Radius::default(), Message::GitPull))
            .push(part(PUSH, commits(PUSH, status.ahead), push, Radius::default().right(round), Message::GitPush));
    }
    parts.into()
}

/// `Pull 2 commits`, or only the verb when none are known of.
fn commits(verb: &str, count: usize) -> String {
    match count {
        0 => verb.to_owned(),
        1 => format!("{verb} 1 commit"),
        count => format!("{verb} {count} commits"),
    }
}

/// How far the branch is from its remote one, such as `↑2 ↓1`.
pub fn distance(status: &GitStatus) -> Option<String> {
    let part = |arrow: &str, count| (count > 0).then(|| format!("{arrow}{count}"));
    let parts: Vec<String> = [part("↑", status.ahead), part("↓", status.behind)].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn content<'a>(state: BarState<'a>, width: f32) -> Element<'a, Message> {
    let width = if state.frame.is_some() { width } else { width + CONTROLS_WIDTH };
    let narrow = width < ROOM_FOR_WORDS;
    let title = title(state, narrow);
    let title = match state.frame {
        Some(frame) => drag_area(frame, title),
        None => title,
    };
    let mut line = row![].spacing(6).align_y(Alignment::Center);
    // First, next to the list of terminals the new one joins.
    if let Some(workspace) = state.workspace {
        line = line.push(new_terminal(workspace, state.shells)).push(style::separator());
    }
    line = line.push(title);
    let failed = state.workspace.and_then(|workspace| workspace.tabs.as_ref()).map(Tabs::active).filter(|tab| tab.lost());
    line = line.push(failed.map(|tab| reconnect(tab.id)));
    if let Some(workspace) = state.workspace {
        line = line.push(workspace.git.as_ref().map(|status| repository(workspace, status, width)));
        if width >= ROOM_FOR_LEVEL {
            line = line.push(level(workspace, state.popup, narrow));
        }
        line = line.push(style::separator());
        let all = width >= ROOM_FOR_TOOLS;
        let mut tools = row![].spacing(2);
        if all {
            tools = tools.push(tool(Icon::Search, SEARCH, Message::Commands(CommandMessage::Open), false));
        }
        // A bookmark's terminal runs elsewhere, so local variables and files do not apply.
        if let Some(bookmark) = &workspace.record.ssh {
            if all {
                let open = bookmark.forwards.iter().any(|forward| workspace.carries(forward));
                tools = tools.push(tool(Icon::Ports, PORTS, Message::Ports(PortsMessage::Open(workspace.record.id)), open));
            }
            tools = tools.push(tool(Icon::Panel, REMOTE_FILES, Message::ToggleFiles, state.files_open));
        } else if workspace.tabs.is_some() {
            if all {
                tools = tools.push(tool(Icon::Sliders, ENVIRONMENT, Message::OpenEnvDialog, false));
            }
            tools = tools.push(tool(Icon::Panel, FILES, Message::ToggleFiles, state.files_open));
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
        .padding(iced::Padding { left: 9.0, right: 6.0, ..iced::Padding::ZERO })
        .into()
}

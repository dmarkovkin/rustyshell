//! The bar above the terminal: tabs as pills, then the buttons for the panels and dialogs.

use iced::widget::{button, container, responsive, row, text};
use iced::{Alignment, Element, Length};

use super::commands::CommandMessage;
use super::link_view::link_color;
use super::links::LinkMessage;
use crate::terminal::TerminalId;
use super::rename::{RenameTarget, Renaming, rename_field, renamable};
use super::icons::{Icon, SMALL, icon, row_button, tool, tool_id};
use super::style::{self, FAINT, MUTED, RAISED, TEXT_SIZE};
use super::window_frame::{CONTROLS_WIDTH, MIN_DRAG_WIDTH, WindowState, controls, drag_area};
use super::{Message, Tab};
use crate::tabs::Tabs;

const TAB_WIDTH: f32 = 190.0;
const TAB_GAP: f32 = 4.0;
pub const BAR_HEIGHT: f32 = 30.0;
/// Room kept for the buttons after the tabs.
const BUTTONS_WIDTH: f32 = 150.0;
/// The outline of a linked tab and of a linked group in the sidebar.
pub const LINK_BORDER: f32 = 2.0;
/// Names the button that closes a tab, which has no text to find it by.
pub const CLOSE_TAB: &str = "Close tab";
pub const NEW_TAB: &str = "New tab  Ctrl+Shift+T";
pub const COMMANDS: &str = "Commands  Ctrl+Shift+P";
pub const ENVIRONMENT: &str = "Environment";
pub const FILES: &str = "Files and git  Ctrl+Shift+E";

/// What the bar needs besides the tabs.
pub struct BarState<'a> {
    /// A bookmark's terminal runs elsewhere, so local variables and files do not apply.
    pub local: bool,
    pub files_open: bool,
    pub renaming: Option<&'a Renaming>,
    /// The group color of each tab that has links.
    pub linked: Vec<(TerminalId, u8)>,
    /// The window's state, when the application draws its frame: the bar then holds its buttons.
    pub frame: Option<&'a WindowState>,
}

fn tab_view<'a>(tab: &'a Tab, active: bool, width: f32, renaming: Option<&'a Renaming>, group: Option<u8>) -> Element<'a, Message> {
    let status = tab.status();
    let title: Element<'_, Message> = match renaming.filter(|renaming| renaming.target == RenameTarget::Tab(tab.id)) {
        Some(renaming) => rename_field(renaming),
        None => {
            let title = container(text(tab.numbered_label()).size(TEXT_SIZE).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill);
            renamable(title.into(), Message::SelectTab(tab.id), RenameTarget::Tab(tab.id))
        }
    };
    let label = row![
        icon(Icon::Terminal, SMALL, if active { MUTED } else { FAINT }),
        container(title).width(Length::Fill),
        style::status_dot(status),
    ]
    .spacing(7)
    .align_y(Alignment::Center);
    let select = button(label)
        .padding([4, 8])
        .width(Length::Fill)
        .style(style::tab(active))
        .on_press(Message::SelectTab(tab.id));
    // The chain and the outline wear the color of the tab's group.
    let chain = icon(Icon::Link, SMALL, group.map_or(FAINT, link_color));
    let link = button(chain).padding(5).style(style::plain).on_press(Message::Link(LinkMessage::Open(tab.id)));
    let close = container(row_button(Icon::Close, FAINT, Message::CloseTab(tab.id))).id(tool_id(CLOSE_TAB));
    let background = if active { RAISED } else { iced::Color::TRANSPARENT };
    let (border, thickness) = group.map_or((background, 1.0), |group| (link_color(group), LINK_BORDER));
    container(row![select, link, close].align_y(Alignment::Center))
        .width(width - TAB_GAP)
        .style(style::outlined(background, border, thickness))
        .into()
}

fn tabs_row<'a>(tabs: &'a Tabs<Tab>, available: f32, state: &BarState<'a>) -> Element<'a, Message> {
    let count = tabs.iter().count() as f32;
    let reserved = BUTTONS_WIDTH + if state.frame.is_some() { CONTROLS_WIDTH + MIN_DRAG_WIDTH } else { 0.0 };
    let width = ((available - reserved) / count).min(TAB_WIDTH);
    let active = tabs.active_index();
    let group = |id| state.linked.iter().find(|(tab, _)| *tab == id).map(|(_, group)| *group);
    let items = tabs.iter().enumerate().map(|(index, tab)| tab_view(tab, index == active, width, state.renaming, group(tab.id)));
    let commands = tool(Icon::List, COMMANDS, Message::Commands(CommandMessage::Open), false);
    let mut buttons = row![commands].spacing(2);
    if state.local {
        buttons = buttons
            .push(tool(Icon::Sliders, ENVIRONMENT, Message::OpenEnvDialog, false))
            .push(tool(Icon::Panel, FILES, Message::ToggleFiles, state.files_open));
    }
    let items = row(items).push(tool(Icon::Plus, NEW_TAB, Message::NewTab, false));
    let items = match state.frame {
        Some(frame) => items.push(drag_area(frame)).push(buttons).push(controls(frame)),
        None => items.push(container(buttons).align_right(Length::Fill)),
    };
    items
        .spacing(TAB_GAP)
        .align_y(Alignment::Center)
        .into()
}

/// The bar over a workspace without terminals, when it holds the window's buttons.
pub fn window_bar<'a>(frame: &WindowState) -> Element<'a, Message> {
    row![drag_area(frame), controls(frame)].height(BAR_HEIGHT).align_y(Alignment::Center).into()
}

pub fn tab_bar<'a>(tabs: &'a Tabs<Tab>, state: BarState<'a>) -> Element<'a, Message> {
    container(responsive(move |size| tabs_row(tabs, size.width, &state)))
        .width(Length::Fill)
        .height(BAR_HEIGHT)
        .into()
}

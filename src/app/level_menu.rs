//! What a workspace's level opens: the menu of isolation levels and, for a sandbox, the
//! settings of what it may reach, which drop from the button that was pressed, and the question
//! before a change of level closes terminals.

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length};

use super::access::{AccessDialog, AccessMessage};
use super::access_view::access_dialog;
use super::groups::ItemMenu;
use super::icons::{Icon, SMALL, icon};
use super::item_menu::menu_of;
use super::modal;
use super::style::{self, ACCENT, ERROR, FAINT, SMALL_TEXT_SIZE, TEXT_SIZE, isolation_color};
use super::window_frame::{DIALOG_WIDTH, count_open, open_words};
use super::{App, Message, Workspace};
use crate::sandbox::Isolation;
use crate::store::WorkspaceGroup;
use crate::tabs::Tabs;

const WIDTH: f32 = 250.0;

/// Where a menu of a workspace opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    TopBar,
    /// The workspace's line in the sidebar, whose own menu leads here.
    Sidebar,
}

/// The open menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelMenu {
    pub workspace: u64,
    pub place: Place,
}

/// What drops from a workspace's line, or from its level in the top bar.
#[derive(Clone, Copy)]
pub enum Popup<'a> {
    Levels(&'a Workspace),
    Access(&'a Workspace, &'a AccessDialog),
    /// The menu of its line, or the groups it can move to.
    Item { workspace: &'a Workspace, choosing_group: bool, groups: &'a [WorkspaceGroup] },
}

impl<'a> Popup<'a> {
    pub fn workspace(self) -> u64 {
        match self {
            Self::Levels(workspace) | Self::Access(workspace, _) | Self::Item { workspace, .. } => workspace.record.id,
        }
    }

    pub fn view(self) -> Element<'a, Message> {
        match self {
            Self::Levels(workspace) => level_menu(workspace),
            Self::Access(workspace, dialog) => access_dialog(workspace, dialog),
            Self::Item { workspace, choosing_group, groups } => menu_of(workspace, choosing_group, groups),
        }
    }
}

impl App {
    /// The open menu or settings and where they show. The top bar has only the active
    /// workspace's level, so what belongs to another one shows at its line in the sidebar.
    pub(super) fn popup(&self) -> Option<(Popup<'_>, Place)> {
        let find = |id: u64| self.workspaces.iter().find(|item| item.record.id == id);
        let (popup, place) = match (&self.access_dialog, self.level_menu) {
            (Some(dialog), _) => (Popup::Access(find(dialog.workspace)?, dialog), dialog.place),
            (None, Some(menu)) => (Popup::Levels(find(menu.workspace)?), menu.place),
            (None, None) => {
                let (id, choosing_group) = match self.item_menu? {
                    ItemMenu::Workspace(id) => (id, false),
                    ItemMenu::GroupsFor(id) => (id, true),
                    ItemMenu::Group(_) => return None,
                };
                (Popup::Item { workspace: find(id)?, choosing_group, groups: &self.groups }, Place::Sidebar)
            }
        };
        let active = self.active_workspace().map(|workspace| workspace.record.id);
        Some((popup, if active == Some(popup.workspace()) { place } else { Place::Sidebar }))
    }
}

fn level_item(workspace: &Workspace, level: Isolation) -> Element<'_, Message> {
    let current = workspace.record.isolation == level;
    let words = column![text(level.label()).size(TEXT_SIZE), text(level.summary()).size(SMALL_TEXT_SIZE).color(FAINT)].spacing(1);
    let mut line = row![icon(Icon::Shield, SMALL, isolation_color(level)), container(words).width(Length::Fill)].spacing(10).align_y(Alignment::Center);
    if current {
        line = line.push(icon(Icon::Check, SMALL, ACCENT));
    }
    button(line)
        .padding([6, 10])
        .width(Length::Fill)
        .style(style::item(current))
        .on_press(Message::SetIsolation { workspace: workspace.record.id, level })
        .into()
}

/// Opens the settings of what the sandbox may reach besides the project.
fn access_item(workspace: &Workspace) -> Element<'_, Message> {
    let access = &workspace.record.access;
    let mut reach = Vec::new();
    if access.docker {
        reach.push("Docker".to_owned());
    }
    match access.writable.len() {
        0 => {}
        1 => reach.push("1 folder".to_owned()),
        count => reach.push(format!("{count} folders")),
    }
    let summary = if reach.is_empty() { "project only".to_owned() } else { reach.join(", ") };
    let words = column![text("Access…").size(TEXT_SIZE), text(summary).size(SMALL_TEXT_SIZE).color(FAINT)].spacing(1);
    let line = row![icon(Icon::Sliders, SMALL, style::MUTED), words].spacing(10).align_y(Alignment::Center);
    button(line)
        .padding([6, 10])
        .width(Length::Fill)
        .style(style::item(false))
        .on_press(Message::Access(AccessMessage::Open(workspace.record.id)))
        .into()
}

/// Asks before a workspace with open terminals changes its level, as that ends them.
pub fn level_question(workspace: &Workspace, level: Isolation) -> Element<'_, Message> {
    let (open, working) = count_open(workspace.tabs.iter().flat_map(Tabs::iter));
    let words = |words| text(words).size(TEXT_SIZE).color(style::MUTED);
    let state = column![words(open_words(open, working)), words(format!("{} will be closed, which ends the programs inside.", if open == 1 { "It" } else { "They" }))].spacing(4);
    let buttons = row![modal::quiet("Cancel", Message::Escape), modal::main_with_care("Change", Message::ConfirmLevel)];
    let title = modal::title(format!("Change the level to {}?", level.label()), &workspace.record.name);
    modal::modal(modal::parts(column![title, state], modal::footer(modal::hint("Enter changes it, Escape keeps the terminals."), buttons)), DIALOG_WIDTH)
}

fn level_menu(workspace: &Workspace) -> Element<'_, Message> {
    let mut items = column(Isolation::available().iter().map(|level| level_item(workspace, *level))).spacing(2);
    if workspace.tabs.is_some() {
        items = items.push(container(text("Changing closes its terminals.").size(SMALL_TEXT_SIZE).color(ERROR)).padding([4, 10]));
    }
    if workspace.record.isolation != Isolation::Full {
        items = items.push(container(style::stripe(1.0, style::LINE)).padding([3, 0])).push(access_item(workspace));
    }
    container(items).width(WIDTH).padding(6).into()
}

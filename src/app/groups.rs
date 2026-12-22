//! The named groups of workspaces, and what the menus of a workspace and of a group change.

use iced::widget::{Id, operation};
use iced::Task;

use super::rename::{RenameMessage, RenameTarget, input_id};
use super::reveal::reveal;
use super::slots::{List, Spot, move_to, next_slot, sort};
use super::{App, Message, Workspace};
use crate::store::{WorkspaceGroup, WorkspaceRecord};
use crate::tile::{Hue, typed_letters};

/// What a new group is called until the user names it.
const NEW_GROUP: &str = "New group";
/// A workspace without terminals that was not opened for so many seconds is shown quieter.
const LONG_AGO: i64 = 7 * 24 * 60 * 60;

/// What a menu of the sidebar belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemMenu {
    Workspace(u64),
    /// The groups a workspace can move to, which its menu leads to.
    GroupsFor(u64),
    Group(u64),
}

#[derive(Debug, Clone)]
pub enum GroupMessage {
    Menu(ItemMenu),
    SetHue { workspace: u64, hue: Hue },
    LettersChanged { workspace: u64, text: String },
    /// Moves a workspace to the end of a group, or out of its group.
    MoveTo { workspace: u64, group: Option<u64> },
    /// Makes a group of one workspace and has the user name it.
    New { workspace: u64 },
    Fold(u64),
    /// Moves a group one place up or down.
    Step { group: u64, up: bool },
    /// Takes a group away. Its workspaces stay in the list.
    Remove(u64),
}

/// Names the sidebar's list, and a group's line in it.
pub fn sidebar_list_id() -> Id {
    Id::new("sidebar-list")
}

pub fn group_id(group: u64) -> Id {
    Id::from(format!("group:{group}"))
}

/// Whether a workspace that has no terminals was left alone long enough to step back.
pub fn is_old(record: &WorkspaceRecord, now: i64) -> bool {
    record.opened.is_some_and(|opened| now.saturating_sub(opened) > LONG_AGO)
}

/// Moves the workspaces of a group behind those outside any, with the gaps between them.
fn dissolve(workspaces: &mut [Workspace], group: u64) {
    let records = || workspaces.iter().map(|item| &item.record).filter(|record| record.group == Some(group));
    let first = records().map(|record| record.slot).min().unwrap_or(0);
    let end = next_slot(workspaces, List::Folders);
    for item in workspaces.iter_mut().filter(|item| item.record.group == Some(group)) {
        item.record.slot = end + item.record.slot - first;
        item.record.group = None;
    }
}

impl App {
    pub(super) fn group_message(&mut self, message: GroupMessage) -> Task<Message> {
        match message {
            GroupMessage::Menu(menu) => {
                self.close_forms();
                self.item_menu = Some(menu);
            }
            GroupMessage::SetHue { workspace, hue } => self.change_record(workspace, |record| record.hue = Some(hue)),
            GroupMessage::LettersChanged { workspace, text } => {
                self.change_record(workspace, |record| record.letters = typed_letters(&text));
            }
            GroupMessage::MoveTo { workspace, group } => {
                self.item_menu = None;
                let list = group.map_or(List::Folders, List::Group);
                self.rearrange(|workspaces, groups| move_to(workspaces, groups, workspace, Spot { list, slot: None }));
            }
            GroupMessage::New { workspace } => return self.new_group(workspace),
            GroupMessage::Fold(id) => {
                if let Some(group) = self.groups.iter_mut().find(|group| group.id == id) {
                    group.collapsed = !group.collapsed;
                    self.save();
                }
            }
            GroupMessage::Step { group, up } => {
                self.item_menu = None;
                let Some(from) = self.groups.iter().position(|item| item.id == group) else { return Task::none() };
                let to = if up { from.checked_sub(1) } else { Some(from + 1).filter(|to| *to < self.groups.len()) };
                if let Some(to) = to {
                    self.groups.swap(from, to);
                    self.arrange();
                    self.save();
                }
            }
            GroupMessage::Remove(id) => {
                self.item_menu = None;
                dissolve(&mut self.workspaces, id);
                self.groups.retain(|group| group.id != id);
                self.arrange();
                self.save();
            }
        }
        Task::none()
    }

    /// Puts the workspaces in the order of their places.
    pub(super) fn arrange(&mut self) {
        let active = self.active_workspace().map(|workspace| workspace.record.id);
        sort(&mut self.workspaces, &self.groups);
        self.active = active.and_then(|id| self.workspaces.iter().position(|workspace| workspace.record.id == id));
    }

    fn change_record(&mut self, id: u64, change: impl FnOnce(&mut WorkspaceRecord)) {
        if let Some(item) = self.workspaces.iter_mut().find(|item| item.record.id == id) {
            change(&mut item.record);
            self.save();
        }
    }

    fn new_group(&mut self, workspace: u64) -> Task<Message> {
        let id = self.groups.iter().map(|group| group.id).max().unwrap_or(0) + 1;
        self.groups.push(WorkspaceGroup { id, name: NEW_GROUP.to_owned(), collapsed: false });
        self.rearrange(|workspaces, groups| move_to(workspaces, groups, workspace, Spot { list: List::Group(id), slot: None }));
        // The new group stands below the others, perhaps out of view.
        let name = self.rename_message(RenameMessage::Start(RenameTarget::Group(id)));
        reveal(sidebar_list_id(), group_id(id), 0.0).chain(name).chain(operation::select_all(input_id()))
    }
}

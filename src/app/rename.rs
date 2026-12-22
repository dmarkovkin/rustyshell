//! Renaming a workspace, a bookmark, a group or a tab in place: a double click turns the name into a field.

use iced::widget::{Id, mouse_area, operation, text_input};
use iced::{Element, Task};

use super::style::{self, TEXT_SIZE};
use super::{App, Message};
use crate::terminal::TerminalId;

const MAX_NAME: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameTarget {
    Workspace(u64),
    Group(u64),
    Tab(TerminalId),
}

pub struct Renaming {
    pub target: RenameTarget,
    pub text: String,
}

#[derive(Debug, Clone)]
pub enum RenameMessage {
    Start(RenameTarget),
    Text(String),
    Submit,
}

pub fn input_id() -> Id {
    Id::new("rename")
}

/// The field that replaces a name while it is renamed.
pub fn rename_field(renaming: &Renaming) -> Element<'_, Message> {
    text_input("name", &renaming.text)
        .id(input_id())
        .size(TEXT_SIZE)
        .padding([1, 4])
        .style(style::input)
        .on_input(|text| Message::Rename(RenameMessage::Text(text)))
        .on_submit(Message::Rename(RenameMessage::Submit))
        .into()
}

/// A name that a click selects and a double click starts renaming.
pub fn renamable<'a>(name: Element<'a, Message>, select: Message, target: RenameTarget) -> Element<'a, Message> {
    mouse_area(name).on_press(select).on_double_click(Message::Rename(RenameMessage::Start(target))).into()
}

impl App {
    fn current_name(&self, target: RenameTarget) -> Option<String> {
        match target {
            RenameTarget::Workspace(id) => {
                self.workspaces.iter().find(|item| item.record.id == id).map(|item| item.record.name.clone())
            }
            RenameTarget::Group(id) => self.groups.iter().find(|group| group.id == id).map(|group| group.name.clone()),
            RenameTarget::Tab(id) => {
                let (workspace, tab) = self.locate(id)?;
                self.workspaces[workspace].tabs.as_ref()?.iter().nth(tab).map(|tab| tab.label().to_owned())
            }
        }
    }

    pub(super) fn rename_message(&mut self, message: RenameMessage) -> Task<Message> {
        match message {
            RenameMessage::Start(target) => {
                let Some(text) = self.current_name(target) else { return Task::none() };
                self.close_forms();
                self.renaming = Some(Renaming { target, text });
                operation::focus(input_id()).chain(operation::move_cursor_to_end(input_id()))
            }
            RenameMessage::Text(text) => {
                if let Some(renaming) = &mut self.renaming {
                    renaming.text = text.chars().take(MAX_NAME).collect();
                }
                Task::none()
            }
            RenameMessage::Submit => {
                if let Some(renaming) = self.renaming.take() {
                    self.apply_name(renaming.target, renaming.text.trim());
                }
                Task::none()
            }
        }
    }

    /// An empty name gives a tab back the title its program sets, and leaves a workspace or a group as it was.
    fn apply_name(&mut self, target: RenameTarget, name: &str) {
        match target {
            RenameTarget::Workspace(id) => {
                let item = self.workspaces.iter_mut().find(|item| item.record.id == id);
                if let Some(item) = item.filter(|_| !name.is_empty()) {
                    item.record.name = name.to_owned();
                    self.save();
                }
            }
            RenameTarget::Group(id) => {
                let group = self.groups.iter_mut().find(|group| group.id == id);
                if let Some(group) = group.filter(|_| !name.is_empty()) {
                    group.name = name.to_owned();
                    self.save();
                }
            }
            RenameTarget::Tab(id) => {
                let Some((workspace, tab)) = self.locate(id) else { return };
                if let Some(tabs) = &mut self.workspaces[workspace].tabs {
                    let tab = tabs.get_mut(tab);
                    tab.name = (!name.is_empty()).then(|| name.to_owned());
                    // The channel calls the terminal by its new name from now on.
                    self.hub.rename(id, tab.link_label());
                }
            }
        }
    }
}

//! What a right click in the sidebar opens: the menu of a workspace, the groups it can move
//! to, and the menu of a group.

use iced::widget::{Column, button, column, container, row, text};
use iced::{Alignment, Element, Length};

use super::groups::{GroupMessage, ItemMenu};
use super::icons::{Icon, SMALL, icon};
use super::level_menu::Place;
use super::modal::field;
use super::ports_view::PortsMessage;
use super::rename::{RenameMessage, RenameTarget};
use super::style::{self, ACCENT, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT_SIZE, isolation_color};
use super::tile_view::{self, Tile};
use super::{Message, Workspace};
use crate::look::Shade;
use crate::store::WorkspaceGroup;
use crate::tile::{Hue, letters_of};

const WIDTH: f32 = 250.0;
const LETTERS_WIDTH: f32 = 56.0;
/// More groups than fit here scroll.
const GROUPS_HEIGHT: f32 = 300.0;
pub const MOVE: &str = "Move to group";
pub const NEW: &str = "New group…";
pub const NO_GROUP: &str = "No group";
pub const LEVEL: &str = "Isolation level";
pub const RENAME: &str = "Rename";
pub const EDIT: &str = "Edit connection…";
pub const PORTS: &str = "Forwarded ports…";
/// The most forwarded ports a menu lists.
const MOST_PORTS: usize = 6;
pub const REMOVE_GROUP: &str = "Remove group";

fn send(message: GroupMessage) -> Message {
    Message::Groups(message)
}

fn small<'a>(words: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(words).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None)
}

fn separator<'a>() -> Element<'a, Message> {
    container(style::stripe(1.0, style::LINE)).padding([3, 0]).into()
}

/// A line of a menu, with what stands at its end. Without a message it cannot be pressed.
fn line<'a>(picture: (Icon, Shade), label: &'a str, end: Option<Element<'a, Message>>, message: Option<Message>) -> Element<'a, Message> {
    let color = if message.is_some() { style::TEXT } else { style::DIM };
    let label = text(label).size(TEXT_SIZE).color(color).wrapping(text::Wrapping::None);
    let content = row![icon(picture.0, SMALL, picture.1), container(label).clip(true).width(Length::Fill)].push(end).spacing(10).align_y(Alignment::Center);
    button(content).padding([6, 10]).width(Length::Fill).style(style::item(false)).on_press_maybe(message).into()
}

/// The end of a line that leads to a further choice: what is chosen now.
fn leads<'a>(chosen: &'a str) -> Element<'a, Message> {
    row![container(small(chosen)).clip(true).max_width(90), icon(Icon::Next, 10.0, FAINT)].spacing(6).align_y(Alignment::Center).into()
}

fn menu<'a>(items: Column<'a, Message>) -> Element<'a, Message> {
    container(items.spacing(2)).width(WIDTH).padding(6).into()
}

/// The colors a tile can have, each with its letters, and the letters themselves.
fn tile_choice(workspace: &Workspace) -> Element<'_, Message> {
    let record = &workspace.record;
    let (id, tile) = (record.id, Tile::of(record));
    let color = |hue: Hue| -> Element<'_, Message> {
        let chosen = record.hue == Some(hue);
        let ring = if chosen { ACCENT.color() } else { iced::Color::TRANSPARENT };
        let choice = button(tile.clone().in_hue(hue).view(tile_view::SIZE)).padding(3).on_press(send(GroupMessage::SetHue { workspace: id, hue }));
        choice.style(move |_, _| button::Style { border: iced::Border { color: ring, width: 1.5, radius: 8.0.into() }, ..button::Style::default() }).into()
    };
    let letters = field(&letters_of(&record.name), record.letters.as_deref().unwrap_or_default())
        .on_input(move |text| send(GroupMessage::LettersChanged { workspace: id, text }))
        .on_submit(Message::Escape)
        .width(LETTERS_WIDTH);
    let letters = row![container(text("Letters").size(TEXT_SIZE)).width(Length::Fill), letters].align_y(Alignment::Center);
    column![row(Hue::ALL.map(color)).spacing(1), container(letters).padding(iced::Padding { left: 4.0, right: 4.0, ..iced::Padding::ZERO })]
        .spacing(8)
        .padding([4, 6])
        .into()
}

fn workspace_menu<'a>(workspace: &'a Workspace, groups: &'a [WorkspaceGroup]) -> Element<'a, Message> {
    let record = &workspace.record;
    let id = record.id;
    let rename = Message::Rename(RenameMessage::Start(RenameTarget::Workspace(id)));
    let mut items = column![tile_choice(workspace), separator(), line((Icon::Pencil, MUTED), RENAME, None, Some(rename))];
    if record.ssh.is_none() {
        let group = groups.iter().find(|group| Some(group.id) == record.group).map_or("none", |group| group.name.as_str());
        let shield = (Icon::Shield, isolation_color(record.isolation));
        items = items
            .push(line((Icon::Folder, MUTED), MOVE, Some(leads(group)), Some(send(GroupMessage::Menu(ItemMenu::GroupsFor(id))))))
            .push(line(shield, LEVEL, Some(leads(record.isolation.label())), Some(Message::ToggleLevelMenu(id, Place::Sidebar))));
    }
    if let Some(bookmark) = &record.ssh {
        items = items.push(line((Icon::Gear, MUTED), EDIT, None, Some(Message::EditSsh(id))));
        items = items.push(line((Icon::Ports, MUTED), PORTS, None, Some(Message::Ports(PortsMessage::Open(id)))));
        // Those that are open now lead to a browser from here too.
        for forward in bookmark.forwards.iter().filter(|forward| workspace.carries(forward)).take(MOST_PORTS) {
            if let Some(address) = forward.address() {
                let label = text(format!("Open {}", forward.listens())).size(TEXT_SIZE).wrapping(text::Wrapping::None);
                let content = row![icon(Icon::External, SMALL, MUTED), container(label).clip(true).width(Length::Fill)].spacing(10).align_y(Alignment::Center);
                items = items.push(button(content).padding([6, 10]).width(Length::Fill).style(style::item(false)).on_press(Message::Ports(PortsMessage::Browse(address))));
            }
        }
    }
    menu(items)
}

fn groups_menu<'a>(workspace: &'a Workspace, groups: &'a [WorkspaceGroup]) -> Element<'a, Message> {
    let id = workspace.record.id;
    let choice = |label: &'a str, group: Option<u64>| {
        let chosen = workspace.record.group == group;
        let check = chosen.then(|| icon(Icon::Check, SMALL, ACCENT));
        // The one it is in only closes the menu.
        let message = if chosen { Message::Escape } else { send(GroupMessage::MoveTo { workspace: id, group }) };
        line((Icon::Folder, MUTED), label, check, Some(message))
    };
    let back = line((Icon::Previous, MUTED), MOVE, None, Some(send(GroupMessage::Menu(ItemMenu::Workspace(id)))));
    let choices = column![choice(NO_GROUP, None)].extend(groups.iter().map(|group| choice(&group.name, Some(group.id)))).spacing(2);
    let choices = container(style::scroll(choices).height(Length::Shrink)).max_height(GROUPS_HEIGHT);
    menu(column![back, separator(), choices, separator(), line((Icon::Plus, MUTED), NEW, None, Some(send(GroupMessage::New { workspace: id })))])
}

pub fn group_menu(group: u64, groups: &[WorkspaceGroup]) -> Element<'_, Message> {
    let step = |up: bool, can: bool| can.then_some(send(GroupMessage::Step { group, up }));
    let place = groups.iter().position(|item| item.id == group).unwrap_or(0);
    let rename = Message::Rename(RenameMessage::Start(RenameTarget::Group(group)));
    menu(column![
        line((Icon::Pencil, MUTED), RENAME, None, Some(rename)),
        line((Icon::Up, MUTED), "Move up", None, step(true, place > 0)),
        line((Icon::Down, MUTED), "Move down", None, step(false, place + 1 < groups.len())),
        separator(),
        line((Icon::Minus, MUTED), REMOVE_GROUP, None, Some(send(GroupMessage::Remove(group)))),
        container(small("Its workspaces stay in the list.")).padding([2, 10]),
    ])
}

/// The menu that belongs to a workspace.
pub fn menu_of<'a>(workspace: &'a Workspace, choosing_group: bool, groups: &'a [WorkspaceGroup]) -> Element<'a, Message> {
    if choosing_group { groups_menu(workspace, groups) } else { workspace_menu(workspace, groups) }
}

//! The sidebar: workspaces, what their terminals are doing, and SSH bookmarks.

use std::path::Path;

use iced::widget::{Space, button, column, container, hover, mouse_area, row, scrollable, text};
use iced::{Alignment, Color, Element, Font, Length, font, mouse};

use super::activity_list::activity;
use super::icons::{Icon, SMALL, icon, row_button, tool};
use super::link_view::link_color;
use super::sidebar_forms::{add_form, ssh_form};
use super::style::{self, ERROR, FAINT, LINE, SMALL_TEXT_SIZE, TEXT_SIZE, isolation_color};
use super::rename::{RenameTarget, Renaming, rename_field, renamable};
use super::slots::{SlotDrag, SlotMessage, send};
use super::{AddForm, Message, SshForm, Workspace};
use crate::store::WorkspaceRecord;
use crate::sandbox::Isolation;

pub const SIDEBAR_WIDTH: f32 = 250.0;
const AVATAR_SIZE: f32 = 18.0;
const AVATAR_COLORS: [Color; 8] = [
    style::ACCENT,
    style::GREEN,
    style::ORANGE,
    style::PURPLE,
    style::CYAN,
    style::ERROR,
    style::YELLOW,
    Color::from_rgb8(0x2b, 0xa9, 0x9a),
];
const AVATAR_TEXT: Color = Color::from_rgb8(0x1b, 0x1d, 0x22);
const DETAIL_WIDTH: f32 = 84.0;
/// The height of an empty slot, about that of a workspace's line.
const GAP_HEIGHT: f32 = 28.0;
const BOLD: Font = Font { weight: font::Weight::Bold, ..Font::DEFAULT };

/// A folder as a person reads it, with the home folder shortened.
pub fn short_path(path: &Path) -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// A colored square with the name's first letter. The color follows the name, so it stays put.
pub fn avatar<'a>(name: &str) -> Element<'a, Message> {
    let letter = name.chars().find(|c| c.is_alphanumeric()).map_or('~', |c| c.to_uppercase().next().unwrap_or(c));
    let color = AVATAR_COLORS[name.bytes().fold(0usize, |hash, byte| hash.wrapping_mul(31).wrapping_add(byte.into())) % AVATAR_COLORS.len()];
    container(text(letter.to_string()).size(11).font(BOLD).color(AVATAR_TEXT))
        .center(AVATAR_SIZE)
        .style(style::card(color, color))
        .into()
}

/// One line of the level menu under a workspace.
fn level_item(workspace: &Workspace, level: Isolation) -> Element<'_, Message> {
    let current = workspace.record.isolation == level;
    let label = row![icon(Icon::Shield, SMALL, isolation_color(level)), text(level.label()).size(SMALL_TEXT_SIZE)]
        .spacing(6)
        .align_y(Alignment::Center);
    let item = column![label, text(level.summary()).size(SMALL_TEXT_SIZE).color(FAINT)].spacing(2);
    button(item)
        .padding([4, 12])
        .width(Length::Fill)
        .style(style::choice(current))
        .on_press(Message::SetIsolation { workspace: workspace.record.id, level })
        .into()
}

/// Opens the window of what the sandbox may reach besides the project.
fn access_item(workspace: &Workspace) -> Element<'_, Message> {
    let access = &workspace.record.access;
    let mut reach = Vec::new();
    if access.docker {
        reach.push("docker".to_owned());
    }
    match access.writable.len() {
        0 => {}
        1 => reach.push("1 folder".to_owned()),
        count => reach.push(format!("{count} folders")),
    }
    let summary = if reach.is_empty() { "project only".to_owned() } else { reach.join(", ") };
    let item = column![text("access…").size(SMALL_TEXT_SIZE), text(summary).size(SMALL_TEXT_SIZE).color(FAINT)].spacing(2);
    button(item)
        .padding([4, 12])
        .width(Length::Fill)
        .style(style::choice(false))
        .on_press(Message::Access(super::access::AccessMessage::Open(workspace.record.id)))
        .into()
}

fn level_menu(workspace: &Workspace) -> Element<'_, Message> {
    let mut items = column(Isolation::available().iter().map(|level| level_item(workspace, *level))).spacing(1);
    if workspace.record.isolation != Isolation::Full {
        items = items.push(access_item(workspace));
    }
    if workspace.tabs.is_some() {
        items = items.push(container(text("Changing restarts its terminals.").size(SMALL_TEXT_SIZE).color(ERROR)).padding([2, 12]));
    }
    container(items).padding([2, 8]).into()
}

/// How a workspace's line takes the mouse: as itself, as a handle to drag while Shift is held,
/// or as the one being dragged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grip {
    None,
    Handle,
    Dragged,
}

fn workspace_row<'a>(workspace: &'a Workspace, active: bool, confirming: bool, renaming: Option<&'a Renaming>, linked: &[u8], grip: Grip) -> Element<'a, Message> {
    let record = &workspace.record;
    // A repository shows its branch. Other folders show where they are.
    let detail = match (&record.ssh, &workspace.git) {
        (Some(_), _) => String::new(),
        (None, Some(status)) => status.branch.clone(),
        (None, None) => short_path(&record.directory),
    };
    let label = row![
        avatar(&record.name),
        name_view(record, renaming, grip == Grip::None),
        container(text(detail).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None)).clip(true).max_width(DETAIL_WIDTH),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    // A chain, then a dot in the color of each group its tabs are linked in.
    let label = if linked.is_empty() {
        label
    } else {
        let dots = linked.iter().map(|color| style::dot(link_color(*color)));
        label.push(row![icon(Icon::Link, SMALL, FAINT)].extend(dots).spacing(3).align_y(Alignment::Center))
    };
    let label = label.push(style::status_dot(workspace.status()));
    let select: Element<'a, Message> = match grip {
        Grip::None => button(label).padding([5, 8]).width(Length::Fill).style(style::item(active)).on_press(Message::SelectWorkspace(record.id)).into(),
        Grip::Handle | Grip::Dragged => {
            // A handle looks like the line it stands for, so Shift held for a capital letter
            // changes nothing on screen; only the cursor over it tells.
            let (background, border, color) = match (grip, active) {
                (Grip::Dragged, _) => (style::ACCENT_SOFT, style::ACCENT, style::BRIGHT),
                (_, true) => (style::SELECTED, style::SELECTED, style::BRIGHT),
                _ => (Color::TRANSPARENT, Color::TRANSPARENT, style::TEXT),
            };
            let look = move |theme: &iced::Theme| container::Style { text_color: Some(color), ..style::card(background, border)(theme) };
            let handle = container(label).padding([5, 8]).width(Length::Fill).style(look);
            mouse_area(handle).on_press(send(SlotMessage::Start(record.id))).interaction(mouse::Interaction::Grab).into()
        }
    };
    let (mark, color) = if confirming { (Icon::Question, ERROR) } else { (Icon::Minus, FAINT) };
    let remove = row_button(mark, color, Message::RemoveWorkspace(record.id));
    let mut line = row![select].spacing(2).align_y(Alignment::Center);
    if record.ssh.is_none() {
        let level = row_button(Icon::Shield, isolation_color(record.isolation), Message::ToggleLevelMenu(record.id));
        line = line.push(level);
    }
    container(line.push(remove)).padding([0, 6]).into()
}

/// The name, or the field that renames it. A double click on the name starts renaming, unless
/// the line is a handle to drag.
fn name_view<'a>(record: &'a WorkspaceRecord, renaming: Option<&'a Renaming>, clickable: bool) -> Element<'a, Message> {
    if let Some(renaming) = renaming.filter(|renaming| renaming.target == RenameTarget::Workspace(record.id)) {
        return container(rename_field(renaming)).width(Length::Fill).into();
    }
    let name = container(text(record.name.as_str()).size(TEXT_SIZE).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill);
    if !clickable {
        return name.into();
    }
    renamable(name.into(), Message::SelectWorkspace(record.id), RenameTarget::Workspace(record.id))
}

/// What the list shows besides the workspaces themselves.
pub struct SidebarState<'a> {
    pub active: Option<usize>,
    pub confirming_removal: Option<u64>,
    pub level_menu: Option<u64>,
    pub add_form: Option<&'a AddForm>,
    pub ssh_form: Option<&'a SshForm>,
    /// The key folders the SSH form lists besides `~/.ssh`.
    pub ssh_key_folders: &'a [std::path::PathBuf],
    pub renaming: Option<&'a Renaming>,
    /// Shift is held, so workspaces can be dragged to other slots.
    pub shift: bool,
    pub drag: Option<SlotDrag>,
    /// The colors of each workspace's linked tabs.
    pub linked: std::collections::HashMap<u64, Vec<u8>>,
}

/// A section title with an action on the right.
pub fn heading<'a>(title: &'a str, action: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let title = container(text(title).size(SMALL_TEXT_SIZE).color(FAINT)).width(Length::Fill);
    let mut line = row![title].align_y(Alignment::Center).padding([0, 6]).height(28);
    if let Some(action) = action {
        line = line.push(action);
    }
    container(line).padding([0, 6]).into()
}

/// An empty slot. Hovered, it offers to close, which moves the workspaces below it up.
fn gap<'a>(remote: bool, slot: u32, dragging: bool) -> Element<'a, Message> {
    let base = container(Space::new()).width(Length::Fill).height(GAP_HEIGHT);
    if dragging {
        return base.into();
    }
    let close = row_button(Icon::Minus, FAINT, send(SlotMessage::CloseGap { remote, slot }));
    let top = container(row![Space::new().width(Length::Fill), close].align_y(Alignment::Center)).padding([0, 6]).height(GAP_HEIGHT).center_y(GAP_HEIGHT);
    hover(base, top)
}

fn section<'a>(workspaces: &'a [Workspace], state: &SidebarState<'a>, remote: bool) -> Vec<Element<'a, Message>> {
    let (active, confirming, menu, renaming) = (state.active, state.confirming_removal, state.level_menu, state.renaming);
    // While a workspace of this list is dragged, every slot takes it, and one more at the end.
    let drag = state.drag.filter(|drag| workspaces.iter().any(|workspace| workspace.record.id == drag.id && workspace.record.ssh.is_some() == remote));
    let grip = |id: u64| match (drag, state.shift) {
        (Some(drag), _) if drag.id == id => Grip::Dragged,
        (None, true) => Grip::Handle,
        _ => Grip::None,
    };

    let item = |index: usize| -> Element<'a, Message> {
        let workspace = &workspaces[index];
        let id = Some(workspace.record.id);
        let colors = state.linked.get(&workspace.record.id).map_or(&[][..], Vec::as_slice);
        let row = workspace_row(workspace, active == Some(index), confirming == id, renaming, colors, grip(workspace.record.id));
        if menu == id && drag.is_none() { column![row, level_menu(workspace)].into() } else { row }
    };
    let mut layout = super::slots::layout(workspaces, remote);
    if drag.is_some() {
        layout.push(None);
    }
    let slot = |(slot, index): (usize, Option<usize>)| -> Element<'a, Message> {
        let slot = slot as u32;
        let content = match index {
            Some(index) => item(index),
            None => gap(remote, slot, drag.is_some()),
        };
        let Some(drag) = drag else { return content };
        let target = drag.over == Some(slot);
        let content = container(content).style(move |theme| if target { style::card(style::ACCENT_SOFT, style::ACCENT)(theme) } else { container::Style::default() });
        mouse_area(content).on_enter(send(SlotMessage::Over(slot))).on_exit(send(SlotMessage::Leave(slot))).interaction(mouse::Interaction::Grabbing).into()
    };
    layout.into_iter().enumerate().map(slot).collect()
}

fn divider<'a>() -> Element<'a, Message> {
    container(style::stripe(1.0, LINE)).padding([4, 12]).into()
}

pub const SETTINGS: &str = "Settings";

fn settings_button<'a>() -> Element<'a, Message> {
    let label = row![icon(Icon::Gear, SMALL, FAINT), text(SETTINGS).size(TEXT_SIZE)].spacing(8).align_y(Alignment::Center);
    let open = Message::Settings(super::settings::SettingsMessage::Open);
    container(button(label).padding([5, 8]).width(Length::Fill).style(style::item(false)).on_press(open)).padding([4, 6]).into()
}

pub fn sidebar<'a>(workspaces: &'a [Workspace], state: &SidebarState<'a>, width: f32) -> Element<'a, Message> {
    let add = tool(Icon::Plus, "Add a folder", Message::StartAddWorkspace, false);
    let mut folders = column![heading("Workspaces", Some(add))];
    if let Some(form) = state.add_form {
        folders = folders.push(add_form(form));
    }
    let folders = folders.push(scrollable(column(section(workspaces, state, false)).spacing(2)).height(Length::Fill));

    let add = tool(Icon::Plus, "Add an SSH bookmark", Message::StartAddSsh, false);
    // The form scrolls with the bookmarks, as its key folders may not fit.
    let mut list = column![];
    if let Some(form) = state.ssh_form {
        list = list.push(ssh_form(form, state.ssh_key_folders));
    }
    let list = list.push(column(section(workspaces, state, true)).spacing(2));
    let bookmarks = column![heading("SSH", Some(add)), scrollable(list).height(Length::Fill)];
    // An open form takes the room of the activity list.
    let (activity_share, bookmarks_share) = if state.ssh_form.is_some() { (1, 3) } else { (1, 1) };

    container(column![
        container(folders).height(Length::FillPortion(2)),
        divider(),
        container(activity(workspaces)).height(Length::FillPortion(activity_share)),
        divider(),
        container(bookmarks).height(Length::FillPortion(bookmarks_share)),
        divider(),
        settings_button(),
    ])
    .width(width)
    .height(Length::Fill)
    // Lines the first heading up with the tab bar beside it.
    .padding(iced::Padding { top: 5.0, ..iced::Padding::ZERO })
    .style(style::chrome)
    .into()
}

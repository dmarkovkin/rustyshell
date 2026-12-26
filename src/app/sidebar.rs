//! The sidebar: every terminal under its workspace, the workspaces in their groups, the terminals
//! that wait for the user on top, SSH bookmarks below, and Claude Code's usage with the settings at the bottom.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use iced::widget::{Space, button, column, container, hover, mouse_area, row, stack, text, tooltip};
use iced::{Alignment, Color, Element, Font, Length, font, mouse};

use super::groups::{GroupMessage, ItemMenu, group_id, is_old, sidebar_list_id};
use super::icons::{Icon, SMALL, icon, row_button, row_tool, tip, tool};
use super::item_menu::group_menu;
use super::level_menu::Popup;
use super::link_view::link_color;
use super::links::LinkMessage;
use super::marks::{self, mark};
use super::popover::popover;
use super::style::{self, BRIGHT, CHANGED, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, Status, TEXT, TEXT_SIZE, isolation_color};
use super::rename::{RenameTarget, Renaming, rename_field, renamable};
use super::slots::{List, SlotDrag, SlotMessage, Spot, send};
use super::tile_view::{self, Tile};
use super::top_bar::{SEMIBOLD, distance};
use super::usage_view::{keep_awake, usage_line};
use super::{Message, Tab, Workspace};
use crate::look::Shade;
use crate::graph::age;
use crate::sandbox::Isolation;
use crate::store::WorkspaceGroup;
use crate::terminal::TerminalId;

pub const SIDEBAR_WIDTH: f32 = 284.0;
const HEADING_HEIGHT: f32 = 46.0;
/// The height of a workspace's line, and of an empty slot.
const ROW_HEIGHT: f32 = 32.0;
/// The height of the line of a workspace left alone for long.
const QUIET_HEIGHT: f32 = 26.0;
const GROUP_HEIGHT: f32 = 28.0;
const TAB_HEIGHT: f32 = 30.0;
/// The space left and right of every line.
const MARGIN: f32 = 8.0;
/// The arrow's place at the start of a line. The tile follows, above the marks of terminals.
const ARROW_WIDTH: f32 = 22.0;
/// The space between a tile or a mark and the name it belongs to.
const TILE_GAP: f32 = 8.0;
const LINE_GAP: f32 = 2.0;
/// The columns at the end of a line. What shows there at rest and what the cursor brings each
/// have one of their own, so nothing moves or changes under the cursor.
const COLUMN: f32 = 24.0;
const LINE_END: f32 = 2.0;
/// The space below a workspace's terminals and between the sections.
const GROUP_GAP: f32 = 8.0;
/// So many waiting terminals are pointed out on top; the rest show in the tree.
const NOTICES: usize = 3;
const MEDIUM: Font = Font { weight: font::Weight::Medium, ..Font::DEFAULT };
const WORKSPACES: &str = "Workspaces";
pub const UNGROUPED: &str = "Ungrouped";
pub const SETTINGS: &str = "Settings";
pub const NEW_TAB: &str = "New terminal  Ctrl+Shift+T";
/// Names the button that closes a terminal, which has no text to find it by.
pub const CLOSE_TAB: &str = "Close terminal  Ctrl+Shift+W";
pub const LINK_TAB: &str = "Link with other terminals";
pub const REMOVE: &str = "Remove from the list";

/// A folder as a person reads it, with the home folder shortened.
pub fn short_path(path: &Path) -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// How long a terminal has been at it: seconds at first, then as the history tells ages.
fn elapsed(since: Duration) -> String {
    match since.as_secs() {
        seconds if seconds < 60 => format!("{seconds}s"),
        seconds => age(seconds as i64),
    }
}

fn line_text<'a>(words: impl text::IntoFragment<'a>, size: f32, color: Shade) -> iced::widget::Text<'a> {
    text(words).size(size).color(color).wrapping(text::Wrapping::None)
}

/// How a workspace's line takes the mouse: as itself, as a handle to drag while Shift is held,
/// or as the one being dragged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grip {
    None,
    Handle,
    Dragged,
}

/// The end of a line: one column for each item, empty or not.
fn columns<'a, const COUNT: usize>(items: [Option<Element<'a, Message>>; COUNT], height: f32) -> container::Container<'a, Message> {
    let cell = |item: Option<Element<'a, Message>>| container(item.unwrap_or_else(|| Space::new().into())).center_x(COLUMN).into();
    container(row(items.map(cell)).align_y(Alignment::Center)).center_y(height).padding(iced::Padding { right: LINE_END, ..iced::Padding::ZERO })
}

/// Buttons laid over the same columns of a line while the cursor is on it, in its own color.
fn actions<'a, const COUNT: usize>(buttons: [Option<Element<'a, Message>>; COUNT], height: f32, selected: bool) -> Element<'a, Message> {
    let background = if selected { style::SELECTED } else { style::HOVER };
    let buttons = columns(buttons, height).style(move |theme| style::card(background, background)(theme));
    row![Space::new().width(Length::Fill), buttons].into()
}

/// The branch with the number of changes and how far it is from the remote one. Folders outside
/// a repository show where they are, and a bookmark that is not connected offers to.
fn detail(workspace: &Workspace) -> Element<'_, Message> {
    let record = &workspace.record;
    let mut line = row![].spacing(5).align_y(Alignment::Center);
    match (&record.ssh, &workspace.git) {
        (Some(_), _) if workspace.tabs.is_none() => line = line.push(line_text("connect", SMALL_TEXT_SIZE, FAINT)),
        (Some(_), _) => {}
        (None, Some(status)) => {
            line = line.push(line_text(status.branch.as_str(), SMALL_TEXT_SIZE, FAINT));
            if status.changed > 0 {
                line = line.push(line_text(format!("+{}", status.changed), SMALL_TEXT_SIZE, CHANGED));
            }
            line = line.push(distance(status).map(|words| line_text(words, SMALL_TEXT_SIZE, FAINT)));
        }
        (None, None) => line = line.push(line_text(short_path(&record.directory), SMALL_TEXT_SIZE, FAINT)),
    }
    line.into()
}

/// How a workspace's line shows.
#[derive(Clone, Copy)]
struct Look {
    /// It is the workspace on screen.
    active: bool,
    /// Its terminals are listed below it.
    open: bool,
    /// It was left alone for long, so it steps back: lower, dimmer and without details.
    quiet: bool,
    /// Its removal waits for a second press.
    confirming: bool,
    grip: Grip,
}

impl Look {
    fn height(self) -> f32 {
        if self.quiet { QUIET_HEIGHT } else { ROW_HEIGHT }
    }
}

/// What a sandboxed workspace's line shows of its level. The others show nothing.
fn shield<'a>(workspace: &Workspace) -> Option<Element<'a, Message>> {
    let level = workspace.record.isolation;
    let shown = workspace.record.ssh.is_none() && level != Isolation::Full;
    shown.then(|| tooltip(icon(Icon::Shield, SMALL, isolation_color(level)), tip(text(level.label())), tooltip::Position::Bottom).gap(4).into())
}

/// The content of a workspace's line. `dim` draws it as one that stepped back.
fn workspace_label<'a>(workspace: &'a Workspace, look: Look, dim: bool, title: Element<'a, Message>, state: &SidebarState<'a>) -> Element<'a, Message> {
    let tile = Tile::of(&workspace.record);
    let tile = if dim { tile.outline(tile_view::SIZE) } else { tile.view(tile_view::SIZE) };
    let arrow = icon(if look.open { Icon::Down } else { Icon::Next }, 11.0, FAINT);
    let mut marks = row![].spacing(6).align_y(Alignment::Center);
    if !look.open {
        // The colors of the groups its hidden terminals are linked in.
        let mut groups: Vec<u8> = workspace.tabs.iter().flat_map(|tabs| tabs.iter()).filter_map(|tab| state.linked.get(&tab.id).copied()).collect();
        groups.sort_unstable();
        groups.dedup();
        marks = marks.extend(groups.into_iter().map(|group| style::dot(link_color(group)))).push(workspace.status().map(|status| mark(status, marks::SIZE)));
    }
    let question = look.confirming.then(|| icon(Icon::Question, SMALL, ERROR));
    row![container(arrow).center_x(ARROW_WIDTH), tile, Space::new().width(TILE_GAP), container(title).width(Length::Fill)]
        .push(container(marks.push(shield(workspace))).padding([0, 4]))
        .push(columns([None, question], look.height()))
        .align_y(Alignment::Center)
        .height(look.height())
        .into()
}

/// The name of a workspace with its details, which one that stepped back goes without.
fn workspace_title<'a>(workspace: &'a Workspace, look: Look, dim: bool) -> Element<'a, Message> {
    let (color, font) = match (dim, look.active) {
        (true, _) => (FAINT, MEDIUM),
        (false, true) => (BRIGHT, SEMIBOLD),
        (false, false) => (TEXT, SEMIBOLD),
    };
    let name = line_text(workspace.record.name.as_str(), TEXT_SIZE, color).font(font);
    let title = row![name].push((!dim).then(|| detail(workspace))).spacing(8).align_y(Alignment::Center);
    container(title).clip(true).width(Length::Fill).into()
}

fn workspace_row<'a>(workspace: &'a Workspace, look: Look, state: &SidebarState<'a>) -> Element<'a, Message> {
    let id = workspace.record.id;
    let renaming = state.renaming.filter(|renaming| renaming.target == RenameTarget::Workspace(id));
    // A workspace whose terminals are listed is selected through one of them.
    let selected = look.active && !look.open;
    let title = match renaming {
        Some(renaming) => rename_field(renaming),
        // As a handle to drag, the line is not renamed.
        None if look.grip != Grip::None => workspace_title(workspace, look, look.quiet),
        None => renamable(workspace_title(workspace, look, look.quiet), Message::SelectWorkspace(id), RenameTarget::Workspace(id)),
    };
    let label = workspace_label(workspace, look, look.quiet, title, state);
    if look.grip != Grip::None {
        // A handle looks like the line it stands for, so Shift held for a capital letter
        // changes nothing on screen; only the cursor over it tells.
        let (background, border) = match look.grip {
            Grip::Dragged => (style::ACCENT_SOFT.color(), style::ACCENT.color()),
            _ if selected => (style::SELECTED.color(), style::SELECTED.color()),
            _ => (Color::TRANSPARENT, Color::TRANSPARENT),
        };
        let handle = container(label).width(Length::Fill).style(move |theme| style::card(background, border)(theme));
        return mouse_area(handle).on_press(send(SlotMessage::Start(id))).interaction(mouse::Interaction::Grab).into();
    }
    let base = button(label).padding(0).width(Length::Fill).style(style::item(selected)).on_press(Message::SelectWorkspace(id));
    if renaming.is_some() {
        return base.into();
    }
    let (kind, color) = if look.confirming { (Icon::Question, ERROR) } else { (Icon::Minus, MUTED) };
    let buttons = [
        Some(row_tool(Icon::Plus, NEW_TAB, MUTED, Message::NewTabIn(id))),
        Some(row_tool(kind, REMOVE, color, Message::RemoveWorkspace(id))),
    ];
    let mut top = row![].align_y(Alignment::Center);
    if workspace.tabs.is_some() {
        // Over the arrow, which by itself only shows whether the terminals are listed.
        let fold = button(Space::new().width(Length::Fill).height(Length::Fill)).padding(0).width(ARROW_WIDTH).height(look.height());
        top = top.push(fold.style(|_, _| button::Style::default()).on_press(Message::ToggleCollapsed(id)));
    }
    let top = top.push(actions(buttons, look.height(), selected));
    let line = if look.quiet {
        // Under the cursor it looks as any other. This only covers the line, which still takes
        // the presses.
        let plain = workspace_label(workspace, look, false, workspace_title(workspace, look, false), state);
        let plain = container(plain).width(Length::Fill).style(|theme| style::card(style::HOVER, style::HOVER)(theme));
        hover(base, stack![plain, top])
    } else {
        hover(base, top)
    };
    mouse_area(line).on_right_press(Message::Groups(GroupMessage::Menu(ItemMenu::Workspace(id)))).into()
}

/// What a terminal's state means, in a word or a time.
fn note<'a>(tab: &Tab) -> Option<iced::widget::Text<'a>> {
    let since = || elapsed(tab.since.elapsed());
    match tab.status() {
        Status::Busy => Some(line_text(since(), SMALL_TEXT_SIZE, FAINT)),
        Status::Waiting => Some(line_text(format!("waiting {}", since()), SMALL_TEXT_SIZE, style::WAITING)),
        Status::Unseen => Some(line_text("new output", SMALL_TEXT_SIZE, FAINT)),
        Status::Idle => None,
    }
}

/// A terminal under its workspace. `alike` tells that another one there has the same name, and
/// then its number tells them apart.
fn tab_row<'a>(tab: &'a Tab, alike: bool, state: &SidebarState<'a>) -> Element<'a, Message> {
    let id = tab.id;
    let selected = state.shown == Some(id);
    let renaming = state.renaming.filter(|renaming| renaming.target == RenameTarget::Tab(id));
    let title: Element<'a, Message> = match renaming {
        Some(renaming) => rename_field(renaming),
        None => {
            let color = match tab.status() {
                _ if selected => BRIGHT,
                Status::Waiting | Status::Unseen => BRIGHT,
                // What it is called by has ended.
                _ if tab.is_past() => FAINT,
                _ => TEXT,
            };
            let mut title = row![].push(tab.admin.then(|| icon(Icon::AdminShield, SMALL, MUTED))).push(line_text(tab.label(), TEXT_SIZE, color)).spacing(6).align_y(Alignment::Center);
            if alike {
                title = row![line_text(id.to_string(), SMALL_TEXT_SIZE, FAINT), title].spacing(6).align_y(Alignment::Center);
            }
            renamable(container(title).clip(true).width(Length::Fill).into(), Message::FocusTab(id), RenameTarget::Tab(id))
        }
    };
    let group = state.linked.get(&id).map(|group| link_color(*group));
    let state_mark = container(mark(tab.status(), marks::SIZE)).center_x(tile_view::SIZE);
    let mut label = row![state_mark, container(title).width(Length::Fill)].spacing(TILE_GAP).align_y(Alignment::Center).height(TAB_HEIGHT);
    let linked = group.map(|color| icon(Icon::Link, SMALL, color));
    label = label.push(row![].push(note(tab)).push(columns([linked, None], TAB_HEIGHT)).spacing(4).align_y(Alignment::Center));
    let base = button(label)
        .padding(iced::Padding { left: ARROW_WIDTH, ..iced::Padding::ZERO })
        .width(Length::Fill)
        .style(style::item(selected))
        .on_press(Message::FocusTab(id));
    if renaming.is_some() {
        return base.into();
    }
    let buttons = [
        Some(row_tool(Icon::Link, LINK_TAB, group.unwrap_or(MUTED), Message::Link(LinkMessage::Open(id)))),
        Some(row_tool(Icon::Close, CLOSE_TAB, MUTED, Message::CloseTab(id))),
    ];
    hover(base, actions(buttons, TAB_HEIGHT, selected))
}

/// A workspace with its terminals listed below it. Its menus drop from its line.
fn workspace_view<'a>(workspace: &'a Workspace, look: Look, state: &SidebarState<'a>) -> Element<'a, Message> {
    let popup = state.popup.filter(|popup| popup.workspace() == workspace.record.id);
    let mut lines = column![popover(workspace_row(workspace, look, state), popup.map(Popup::view))].spacing(1);
    if let Some(tabs) = workspace.tabs.as_ref().filter(|_| look.open) {
        for tab in tabs.iter() {
            let alike = tabs.iter().any(|other| other.id != tab.id && other.label() == tab.label());
            lines = lines.push(tab_row(tab, alike, state));
        }
        lines = lines.push(Space::new().height(GROUP_GAP));
    }
    lines.into()
}

/// What the sidebar shows besides the workspaces themselves.
pub struct SidebarState<'a> {
    pub active: Option<usize>,
    /// The terminal on screen.
    pub shown: Option<TerminalId>,
    pub confirming_removal: Option<u64>,
    /// What a workspace's line has open.
    pub popup: Option<Popup<'a>>,
    /// The group whose menu is open.
    pub group_menu: Option<u64>,
    pub groups: &'a [WorkspaceGroup],
    /// The time, in seconds since 1970.
    pub now: i64,
    pub renaming: Option<&'a Renaming>,
    /// Shift is held, so workspaces can be dragged to other slots.
    pub shift: bool,
    pub drag: Option<SlotDrag>,
    /// The group color of each linked terminal.
    pub linked: HashMap<TerminalId, u8>,
    pub usage: &'a crate::usage::Report,
    pub awake: bool,
}

/// A section title with an action on the right.
fn heading<'a>(title: iced::widget::Text<'a>, action: Element<'a, Message>, height: f32) -> Element<'a, Message> {
    let line = row![container(title).width(Length::Fill), action].align_y(Alignment::Center).height(height);
    container(line).padding(iced::Padding { left: MARGIN, ..iced::Padding::ZERO }).into()
}

/// An empty slot. Hovered, it offers to close, which moves the workspaces below it up.
fn gap<'a>(list: List, slot: u32, dragging: bool) -> Element<'a, Message> {
    let base = container(Space::new()).width(Length::Fill).height(ROW_HEIGHT);
    if dragging {
        return base.into();
    }
    let close = row_button(Icon::Minus, FAINT, send(SlotMessage::CloseGap { list, slot }));
    hover(base, row![Space::new().width(Length::Fill), columns([Some(close)], ROW_HEIGHT)])
}

/// The workspace being dragged, if `list` can take it, with the list it comes from.
fn dragged(workspaces: &[Workspace], state: &SidebarState<'_>, list: List) -> Option<(SlotDrag, List)> {
    let drag = state.drag?;
    let from = List::of(&workspaces.iter().find(|workspace| workspace.record.id == drag.id)?.record);
    list.takes(from).then_some((drag, from))
}

/// A place a dragged workspace can be dropped at, which lights up under it.
fn drop_place<'a>(content: Element<'a, Message>, spot: Spot, drag: SlotDrag) -> Element<'a, Message> {
    let target = drag.over == Some(spot);
    let content = container(content).style(move |theme| if target { style::card(style::ACCENT_SOFT, style::ACCENT)(theme) } else { container::Style::default() });
    mouse_area(content).on_enter(send(SlotMessage::Over(spot))).on_exit(send(SlotMessage::Leave(spot))).interaction(mouse::Interaction::Grabbing).into()
}

fn section<'a>(workspaces: &'a [Workspace], state: &SidebarState<'a>, list: List) -> Element<'a, Message> {
    let drag = dragged(workspaces, state, list);
    let grip = |id: u64| match (state.drag, state.shift) {
        (Some(drag), _) if drag.id == id => Grip::Dragged,
        (None, true) => Grip::Handle,
        _ => Grip::None,
    };
    let item = |index: usize| -> Element<'a, Message> {
        let workspace = &workspaces[index];
        let id = workspace.record.id;
        let active = state.active == Some(index);
        let look = Look {
            active,
            open: workspace.tabs.is_some() && !workspace.record.collapsed,
            quiet: !active && workspace.tabs.is_none() && is_old(&workspace.record, state.now),
            confirming: state.confirming_removal == Some(id),
            grip: grip(id),
        };
        workspace_view(workspace, look, state)
    };
    let mut layout = super::slots::layout(workspaces, list);
    // The dragged workspace's own list offers one slot more at its end. The other lists keep
    // their height, or the lines would move away from the cursor: their headings take what
    // goes to the end.
    if drag.is_some_and(|(_, from)| from == list) {
        layout.push(None);
    }
    let slot = |(slot, index): (usize, Option<usize>)| -> Element<'a, Message> {
        let slot = slot as u32;
        let content = match index {
            Some(index) => item(index),
            None => gap(list, slot, drag.is_some()),
        };
        match drag {
            Some((drag, _)) => drop_place(content, Spot { list, slot: Some(slot) }, drag),
            None => content,
        }
    };
    column(layout.into_iter().enumerate().map(slot)).spacing(LINE_GAP).into()
}

/// What the line of a group shows, with the number of its workspaces.
fn group_label<'a>(arrow: Option<Element<'a, Message>>, title: Element<'a, Message>, waits: bool, count: usize) -> Element<'a, Message> {
    let arrow = container(arrow.unwrap_or_else(|| Space::new().into())).center_x(ARROW_WIDTH);
    let count = container(line_text(count.to_string(), SMALL_TEXT_SIZE, FAINT)).center_x(COLUMN);
    row![arrow, container(title).width(Length::Fill)]
        .push(waits.then(|| mark(Status::Waiting, marks::SIZE)))
        .push(container(count).padding(iced::Padding { right: LINE_END, ..iced::Padding::ZERO }))
        .align_y(Alignment::Center)
        .height(GROUP_HEIGHT)
        .into()
}

/// The workspaces outside any group. Below groups they get a title, or they would seem to
/// belong to the last one.
fn ungrouped<'a>(workspaces: &'a [Workspace], state: &SidebarState<'a>) -> Element<'a, Message> {
    let list = section(workspaces, state, List::Folders);
    if state.groups.is_empty() {
        return list;
    }
    let count = workspaces.iter().filter(|workspace| List::of(&workspace.record) == List::Folders).count();
    let title = line_text(UNGROUPED, SMALL_TEXT_SIZE, MUTED).font(SEMIBOLD);
    let title = group_label(None, title.into(), false, count);
    let title = match dragged(workspaces, state, List::Folders) {
        Some((drag, _)) => drop_place(title, Spot { list: List::Folders, slot: None }, drag),
        None => title,
    };
    column![title, list].spacing(LINE_GAP).into()
}

/// The line of a group, which folds it. Folded, it tells whether a terminal in it waits for the
/// user and whether it holds the workspace on screen.
fn group_heading<'a>(group: &'a WorkspaceGroup, workspaces: &'a [Workspace], state: &SidebarState<'a>) -> Element<'a, Message> {
    let id = group.id;
    let list = List::Group(id);
    let members = || workspaces.iter().enumerate().filter(move |(_, workspace)| List::of(&workspace.record) == list);
    let selected = group.collapsed && members().any(|(index, _)| state.active == Some(index));
    let waits = group.collapsed && members().any(|(_, workspace)| workspace.status() == Some(Status::Waiting));
    let fold = Message::Groups(GroupMessage::Fold(id));
    let renaming = state.renaming.filter(|renaming| renaming.target == RenameTarget::Group(id));
    let title = match renaming {
        Some(renaming) => rename_field(renaming),
        None => {
            let name = line_text(group.name.as_str(), SMALL_TEXT_SIZE, if selected { BRIGHT } else { MUTED }).font(SEMIBOLD);
            renamable(container(name).clip(true).width(Length::Fill).into(), fold.clone(), RenameTarget::Group(id))
        }
    };
    let arrow = icon(if group.collapsed { Icon::Next } else { Icon::Down }, 11.0, FAINT);
    let label = group_label(Some(arrow), title, waits, members().count());
    let line = button(label).padding(0).width(Length::Fill).style(style::item(selected));
    let line: Element<'a, Message> = match (renaming, dragged(workspaces, state, list)) {
        (_, Some((drag, _))) => drop_place(line.into(), Spot { list, slot: None }, drag),
        (Some(_), None) => line.into(),
        (None, None) => mouse_area(line.on_press(fold)).on_right_press(Message::Groups(GroupMessage::Menu(ItemMenu::Group(id)))).into(),
    };
    let menu = (state.group_menu == Some(id)).then(|| group_menu(id, state.groups));
    container(popover(line, menu)).id(group_id(id)).into()
}

fn group<'a>(group: &'a WorkspaceGroup, workspaces: &'a [Workspace], state: &SidebarState<'a>) -> Element<'a, Message> {
    let shown = (!group.collapsed).then(|| section(workspaces, state, List::Group(group.id)));
    column![group_heading(group, workspaces, state)].push(shown).spacing(LINE_GAP).into()
}

/// The terminals that wait for the user, longest first, wherever they are. The one on screen is
/// left out: there the question itself shows.
fn waiting<'a>(workspaces: &'a [Workspace], shown: Option<TerminalId>) -> Option<Element<'a, Message>> {
    let mut found: Vec<(&Workspace, &Tab)> = workspaces
        .iter()
        .flat_map(|workspace| workspace.tabs.iter().flat_map(|tabs| tabs.iter()).map(move |tab| (workspace, tab)))
        .filter(|(_, tab)| tab.waits() && Some(tab.id) != shown)
        .collect();
    if found.is_empty() {
        return None;
    }
    found.sort_by_key(|(_, tab)| tab.since);
    let more = found.len().saturating_sub(NOTICES);
    let notice = |(workspace, tab): &(&'a Workspace, &'a Tab)| -> Element<'a, Message> {
        let name = row![
            line_text(workspace.record.name.as_str(), TEXT_SIZE, BRIGHT).font(SEMIBOLD),
            line_text(tab.label(), TEXT_SIZE, BRIGHT),
        ]
        .spacing(6);
        let words = column![container(name).clip(true).width(Length::Fill), line_text("Waiting for your answer", SMALL_TEXT_SIZE, MUTED)].spacing(1);
        let line = row![Tile::of(&workspace.record).view(tile_view::LARGE), words, line_text(elapsed(tab.since.elapsed()), SMALL_TEXT_SIZE, MUTED)]
            .spacing(11)
            .align_y(Alignment::Center);
        button(line).padding([8, 12]).width(Length::Fill).style(style::waiting).on_press(Message::FocusTab(tab.id)).into()
    };
    let mut list = column(found.iter().take(NOTICES).map(notice)).spacing(4);
    if more > 0 {
        list = list.push(container(line_text(format!("and {more} more"), SMALL_TEXT_SIZE, MUTED)).padding([0, 12]));
    }
    Some(container(list).padding(iced::Padding { bottom: 10.0, ..iced::Padding::ZERO }).into())
}

/// Claude Code's usage on the left, small and quiet, and the application's own buttons.
fn footer<'a>(state: &SidebarState<'a>) -> Element<'a, Message> {
    let context = state.shown.and_then(|id| state.usage.context.get(&id).copied());
    let open = Message::Settings(super::settings::SettingsMessage::Open);
    let line = row![usage_line(state.usage, context)].push(keep_awake(state.awake)).push(tool(Icon::Gear, SETTINGS, open, false)).align_y(Alignment::Center);
    column![style::stripe(1.0, style::LINE), container(line).padding(iced::Padding { top: 5.0, bottom: 5.0, left: MARGIN, right: 0.0 })].into()
}

pub fn sidebar<'a>(workspaces: &'a [Workspace], state: &SidebarState<'a>, width: f32) -> Element<'a, Message> {
    let add = tool(Icon::Plus, "Add a folder", Message::StartAddWorkspace, false);
    let title = heading(text(WORKSPACES).size(TEXT_SIZE + 1.0).color(BRIGHT).font(SEMIBOLD), add, HEADING_HEIGHT);
    // An empty list would only take space.
    let outside = !super::slots::layout(workspaces, List::Folders).is_empty() || state.groups.is_empty();
    // With no workspace outside a group, this title is what takes one out of its group.
    let title = match dragged(workspaces, state, List::Folders).filter(|_| !outside) {
        Some((drag, _)) => drop_place(title, Spot { list: List::Folders, slot: None }, drag),
        _ => title,
    };
    let fixed = column![title].push(waiting(workspaces, state.shown));

    let add = tool(Icon::Plus, "Add an SSH bookmark", Message::StartAddSsh, false);
    let ssh = heading(text("SSH").size(SMALL_TEXT_SIZE).color(FAINT), add, ROW_HEIGHT);
    let bookmarks = column![ssh].push(section(workspaces, state, List::Bookmarks)).spacing(LINE_GAP);
    let list = column(state.groups.iter().map(|item| group(item, workspaces, state)))
        .push(outside.then(|| ungrouped(workspaces, state)))
        .push(bookmarks)
        .spacing(GROUP_GAP);
    container(column![fixed, style::scroll(list).id(sidebar_list_id()).height(Length::Fill), footer(state)])
        .width(width)
        .height(Length::Fill)
        .padding([0.0, MARGIN])
        .style(style::outline)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_start_with_seconds() {
        assert_eq!(elapsed(Duration::from_secs(38)), "38s");
        assert_eq!(elapsed(Duration::from_secs(125)), "2m");
    }
}

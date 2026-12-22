//! The sidebar: every terminal under its workspace, the ones that wait for the user on top, SSH
//! bookmarks below, and Claude Code's usage with the settings at the bottom.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use iced::widget::{Space, button, column, container, hover, mouse_area, row, text};
use iced::advanced::widget::{Id, Operation, operation};
use iced::widget::operation::AbsoluteOffset;
use iced::{Alignment, Color, Element, Length, Rectangle, Task, Vector, mouse};

use super::icons::{Icon, SMALL, icon, row_button, row_tool, tool};
use super::level_menu::{Place, Popup};
use super::link_view::link_color;
use super::links::LinkMessage;
use super::marks::{self, mark};
use super::popover::popover;
use super::sidebar_forms::{add_form, ssh_form};
use super::style::{self, BRIGHT, CHANGED, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, Status, TEXT, TEXT_SIZE, isolation_color};
use super::rename::{RenameTarget, Renaming, rename_field, renamable};
use super::slots::{SlotDrag, SlotMessage, send};
use super::top_bar::{SEMIBOLD, distance};
use super::usage_view::{keep_awake, usage_line};
use super::{AddForm, Message, SshForm, Tab, Workspace};
use crate::graph::age;
use crate::sandbox::Isolation;
use crate::terminal::TerminalId;

pub const SIDEBAR_WIDTH: f32 = 284.0;
const HEADING_HEIGHT: f32 = 46.0;
/// The height of a workspace's line, and of an empty slot.
const ROW_HEIGHT: f32 = 32.0;
const TAB_HEIGHT: f32 = 30.0;
/// The space left and right of every line.
const MARGIN: f32 = 8.0;
/// Where a workspace's name begins, past the arrow, and the marks of its terminals.
const ARROW_WIDTH: f32 = 22.0;
const LINE_GAP: f32 = 2.0;
/// The space below a workspace's terminals and between the sections.
const GROUP_GAP: f32 = 8.0;
/// So many waiting terminals are pointed out on top; the rest show in the tree.
const NOTICES: usize = 3;
const WORKSPACES: &str = "Workspaces";
const LIST: &str = "sidebar-list";
const SSH_FORM: &str = "sidebar-ssh-form";
pub const SETTINGS: &str = "Settings";
pub const NEW_TAB: &str = "New terminal  Ctrl+Shift+T";
/// Names the button that closes a terminal, which has no text to find it by.
pub const CLOSE_TAB: &str = "Close terminal  Ctrl+Shift+W";
pub const LINK_TAB: &str = "Link with other terminals";
pub const LEVEL: &str = "Isolation level";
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

fn line_text<'a>(words: impl text::IntoFragment<'a>, size: f32, color: Color) -> iced::widget::Text<'a> {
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

/// Buttons laid over the end of a line while the cursor is on it, in the line's own color.
fn actions<'a>(buttons: Vec<Element<'a, Message>>, height: f32, selected: bool) -> Element<'a, Message> {
    let background = if selected { style::SELECTED } else { style::HOVER };
    let buttons = container(row(buttons).align_y(Alignment::Center))
        .center_y(height)
        .padding([0, 4])
        .style(move |theme| style::card(background, background)(theme));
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
    /// Its removal waits for a second press.
    confirming: bool,
    grip: Grip,
}

fn workspace_row<'a>(workspace: &'a Workspace, look: Look, state: &SidebarState<'a>) -> Element<'a, Message> {
    let record = &workspace.record;
    let id = record.id;
    let renaming = state.renaming.filter(|renaming| renaming.target == RenameTarget::Workspace(id));
    // A workspace whose terminals are listed is selected through one of them.
    let selected = look.active && !look.open;
    let arrow = container(icon(if look.open { Icon::Down } else { Icon::Next }, 11.0, FAINT)).center_x(ARROW_WIDTH);
    let title: Element<'a, Message> = match renaming {
        Some(renaming) => rename_field(renaming),
        None => {
            let name = line_text(record.name.as_str(), TEXT_SIZE, if look.active { BRIGHT } else { TEXT }).font(SEMIBOLD);
            let title = row![name, detail(workspace)].spacing(8).align_y(Alignment::Center);
            let title: Element<'a, Message> = container(title).clip(true).width(Length::Fill).into();
            // As a handle to drag, the line is not renamed.
            if look.grip == Grip::None { renamable(title, Message::SelectWorkspace(id), RenameTarget::Workspace(id)) } else { title }
        }
    };
    let mut label = row![arrow, container(title).width(Length::Fill)].align_y(Alignment::Center).height(ROW_HEIGHT);
    let mut marks = row![].spacing(6).align_y(Alignment::Center);
    if look.confirming {
        marks = marks.push(icon(Icon::Question, SMALL, ERROR));
    }
    if record.ssh.is_none() && record.isolation != Isolation::Full {
        marks = marks.push(icon(Icon::Shield, SMALL, isolation_color(record.isolation)));
    }
    if !look.open {
        // The colors of the groups its hidden terminals are linked in.
        let mut groups: Vec<u8> = workspace.tabs.iter().flat_map(|tabs| tabs.iter()).filter_map(|tab| state.linked.get(&tab.id).copied()).collect();
        groups.sort_unstable();
        groups.dedup();
        marks = marks.extend(groups.into_iter().map(|group| style::dot(link_color(group)))).push(mark(workspace.status(), marks::SIZE));
    }
    label = label.push(container(marks).padding(iced::Padding { left: 6.0, right: 8.0, ..iced::Padding::ZERO }));

    if look.grip != Grip::None {
        // A handle looks like the line it stands for, so Shift held for a capital letter
        // changes nothing on screen; only the cursor over it tells.
        let (background, border) = match look.grip {
            Grip::Dragged => (style::ACCENT_SOFT, style::ACCENT),
            _ if selected => (style::SELECTED, style::SELECTED),
            _ => (Color::TRANSPARENT, Color::TRANSPARENT),
        };
        let handle = container(label).width(Length::Fill).style(move |theme| style::card(background, border)(theme));
        return mouse_area(handle).on_press(send(SlotMessage::Start(id))).interaction(mouse::Interaction::Grab).into();
    }
    let base = button(label).padding(0).width(Length::Fill).style(style::item(selected)).on_press(Message::SelectWorkspace(id));
    if renaming.is_some() {
        return base.into();
    }
    let mut buttons = vec![row_tool(Icon::Plus, NEW_TAB, MUTED, Message::NewTabIn(id))];
    if record.ssh.is_none() {
        buttons.push(row_tool(Icon::Shield, LEVEL, isolation_color(record.isolation), Message::ToggleLevelMenu(id, Place::Sidebar)));
    }
    let (kind, color) = if look.confirming { (Icon::Question, ERROR) } else { (Icon::Minus, MUTED) };
    buttons.push(row_tool(kind, REMOVE, color, Message::RemoveWorkspace(id)));
    let mut top = row![].align_y(Alignment::Center);
    if workspace.tabs.is_some() {
        // Over the arrow, which by itself only shows whether the terminals are listed.
        let fold = button(Space::new().width(Length::Fill).height(Length::Fill)).padding(0).width(ARROW_WIDTH).height(ROW_HEIGHT);
        top = top.push(fold.style(|_, _| button::Style::default()).on_press(Message::ToggleCollapsed(id)));
    }
    hover(base, top.push(actions(buttons, ROW_HEIGHT, selected)))
}

/// What a terminal's state means, in a word or a time.
fn note<'a>(tab: &Tab) -> Option<iced::widget::Text<'a>> {
    let since = || elapsed(tab.since.elapsed());
    match tab.status() {
        Status::Busy => Some(line_text(since(), SMALL_TEXT_SIZE, FAINT)),
        Status::Waiting => Some(line_text(format!("waiting {}", since()), SMALL_TEXT_SIZE, style::WAITING)),
        Status::Unseen => Some(line_text("new output", SMALL_TEXT_SIZE, FAINT)),
        Status::Idle | Status::Stopped => None,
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
            let color = if selected || matches!(tab.status(), Status::Waiting | Status::Unseen) { BRIGHT } else { TEXT };
            let mut title = row![line_text(tab.label(), TEXT_SIZE, color)].spacing(6).align_y(Alignment::Center);
            if alike {
                title = row![line_text(id.to_string(), SMALL_TEXT_SIZE, FAINT), title].spacing(6).align_y(Alignment::Center);
            }
            renamable(container(title).clip(true).width(Length::Fill).into(), Message::FocusTab(id), RenameTarget::Tab(id))
        }
    };
    let group = state.linked.get(&id).map(|group| link_color(*group));
    let mut label = row![mark(tab.status(), marks::SIZE), container(title).width(Length::Fill)].spacing(9).align_y(Alignment::Center).height(TAB_HEIGHT);
    label = label.push(note(tab)).push(group.map(|color| icon(Icon::Link, SMALL, color)));
    let base = button(label)
        .padding(iced::Padding { left: ARROW_WIDTH, right: 8.0, ..iced::Padding::ZERO })
        .width(Length::Fill)
        .style(style::item(selected))
        .on_press(Message::FocusTab(id));
    if renaming.is_some() {
        return base.into();
    }
    let buttons = vec![
        row_tool(Icon::Link, LINK_TAB, group.unwrap_or(MUTED), Message::Link(LinkMessage::Open(id))),
        row_tool(Icon::Close, CLOSE_TAB, MUTED, Message::CloseTab(id)),
    ];
    hover(base, actions(buttons, TAB_HEIGHT, selected))
}

/// A workspace with its terminals listed below it. What its shield opens drops from its line.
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
    /// What the shield of a workspace's line has open.
    pub popup: Option<Popup<'a>>,
    pub add_form: Option<&'a AddForm>,
    pub ssh_form: Option<&'a SshForm>,
    /// The key folders the SSH form lists besides `~/.ssh`.
    pub ssh_key_folders: &'a [std::path::PathBuf],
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
fn gap<'a>(remote: bool, slot: u32, dragging: bool) -> Element<'a, Message> {
    let base = container(Space::new()).width(Length::Fill).height(ROW_HEIGHT);
    if dragging {
        return base.into();
    }
    let close = row_button(Icon::Minus, FAINT, send(SlotMessage::CloseGap { remote, slot }));
    let top = container(row![Space::new().width(Length::Fill), close].align_y(Alignment::Center)).height(ROW_HEIGHT).center_y(ROW_HEIGHT);
    hover(base, top)
}

fn section<'a>(workspaces: &'a [Workspace], state: &SidebarState<'a>, remote: bool) -> Element<'a, Message> {
    // While a workspace of this list is dragged, every slot takes it, and one more at the end.
    let drag = state.drag.filter(|drag| workspaces.iter().any(|workspace| workspace.record.id == drag.id && workspace.record.ssh.is_some() == remote));
    let grip = |id: u64| match (drag, state.shift) {
        (Some(drag), _) if drag.id == id => Grip::Dragged,
        (None, true) => Grip::Handle,
        _ => Grip::None,
    };
    let item = |index: usize| -> Element<'a, Message> {
        let workspace = &workspaces[index];
        let id = workspace.record.id;
        let look = Look {
            active: state.active == Some(index),
            open: workspace.tabs.is_some() && !workspace.record.collapsed,
            confirming: state.confirming_removal == Some(id),
            grip: grip(id),
        };
        workspace_view(workspace, look, state)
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
    column(layout.into_iter().enumerate().map(slot)).spacing(LINE_GAP).into()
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
        let line = row![mark(Status::Waiting, marks::LARGE), words, line_text(elapsed(tab.since.elapsed()), SMALL_TEXT_SIZE, MUTED)]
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
    let mut fixed = column![heading(text(WORKSPACES).size(TEXT_SIZE + 1.0).color(BRIGHT).font(SEMIBOLD), add, HEADING_HEIGHT)];
    // The form stays clear of the list, which may be scrolled anywhere.
    if let Some(form) = state.add_form {
        fixed = fixed.push(add_form(form));
    }
    fixed = fixed.push(waiting(workspaces, state.shown));

    let add = tool(Icon::Plus, "Add an SSH bookmark", Message::StartAddSsh, false);
    let ssh = heading(text("SSH").size(SMALL_TEXT_SIZE).color(FAINT), add, ROW_HEIGHT);
    let form = state.ssh_form.map(|form| container(ssh_form(form, state.ssh_key_folders)).id(SSH_FORM));
    let bookmarks = column![ssh].push(form).push(section(workspaces, state, true)).spacing(LINE_GAP);
    let list = column![section(workspaces, state, false), bookmarks].spacing(GROUP_GAP);
    container(column![fixed, style::scroll(list).id(LIST).height(Length::Fill), footer(state)])
        .width(width)
        .height(Length::Fill)
        .padding([0.0, MARGIN])
        .style(style::outline)
        .into()
}

/// Finds the form that adds a bookmark in the list, to scroll there.
#[derive(Default)]
struct Reveal {
    /// Where the list shows, and how far it is scrolled.
    list: Option<(Rectangle, f32)>,
    form: Option<Rectangle>,
}

/// How far to scroll so that all of the form shows, or its start with the heading if it is too
/// tall for the list.
fn scroll_to_form(list: Rectangle, scrolled: f32, form: Rectangle) -> f32 {
    let bottom = form.y + form.height - list.y - list.height;
    let top = form.y - list.y - ROW_HEIGHT - LINE_GAP;
    scrolled.max(bottom).min(top).max(0.0)
}

impl Operation<Message> for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&Id::new(SSH_FORM)) {
            self.form = Some(bounds);
        }
    }

    fn scrollable(&mut self, id: Option<&Id>, bounds: Rectangle, _: Rectangle, translation: Vector, _: &mut dyn operation::Scrollable) {
        if id == Some(&Id::new(LIST)) {
            self.list = Some((bounds, translation.y));
        }
    }

    fn finish(&self) -> operation::Outcome<Message> {
        let (Some((list, scrolled)), Some(form)) = (self.list, self.form) else { return operation::Outcome::None };
        let offset = AbsoluteOffset { x: None, y: Some(scroll_to_form(list, scrolled, form)) };
        operation::Outcome::Chain(Box::new(operation::scrollable::scroll_to(Id::new(LIST), offset)))
    }
}

/// Scrolls the list to the form that adds a bookmark, which opens below its heading.
pub fn reveal_ssh_form() -> Task<Message> {
    iced::advanced::widget::operate(Reveal::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_start_with_seconds() {
        assert_eq!(elapsed(Duration::from_secs(38)), "38s");
        assert_eq!(elapsed(Duration::from_secs(125)), "2m");
    }

    #[test]
    fn the_list_scrolls_only_as_far_as_the_form_needs() {
        let area = |y, height| Rectangle { x: 0.0, y, width: 200.0, height };
        let list = area(100.0, 400.0);
        assert_eq!(scroll_to_form(list, 0.0, area(200.0, 150.0)), 0.0, "in view already");
        assert_eq!(scroll_to_form(list, 0.0, area(450.0, 150.0)), 100.0, "its end comes into view");
        assert_eq!(scroll_to_form(list, 0.0, area(450.0, 900.0)), 316.0, "its start stays, with the heading");
        assert_eq!(scroll_to_form(list, 500.0, area(450.0, 150.0)), 316.0, "back to a form above");
    }
}

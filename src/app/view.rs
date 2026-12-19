//! What the window shows: cards on a dark background. The sidebar is on the left; the tab bar,
//! the terminal with the file panel beside it, and the status bar are on the right.

use iced::widget::{button, center, column, container, row, stack, text};
use iced::{Alignment, Element, Length};

use super::commands_view::commands_dialog;
use super::env_dialog::env_dialog;
use super::file_panel::file_panel;
use super::git_dialogs::{branch_dialog, commit_dialog, keys_dialog};
use super::icons::{Icon, SMALL, icon};
use super::pane_frame::PaneFrame;
use super::link_view::{LinkState, approval_dialog, link_dialog};
use super::settings_view::{Current, settings_dialog};
use super::sidebar::{SidebarState, short_path, sidebar};
use super::resize::{Divider, handle};
use super::status_bar::status_bar;
use super::style::{self, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE};
use super::tab_bar::{BarState, tab_bar, window_bar};
use super::window_frame::{close_dialog, edges};
use super::{App, Message, Tab, Workspace};
use crate::ssh::SshBookmark;
use crate::preview::selection::Held;
use crate::terminal::view::{Action, TerminalView};

/// The space between cards and around them.
pub const GAP: f32 = 6.0;
/// Keeps a pane's content, whose rows are square, clear of its round corners.
pub const PANE_INSET: f32 = 4.0;
/// The line above a terminal that names its shell and folder.
pub const HEADER_HEIGHT: f32 = 24.0;
pub const BAR_PADDING: f32 = 4.0;
/// How wide a workspace's error may run before it wraps.
const ERROR_WIDTH: f32 = 560.0;

fn pane(content: Element<'_, Message>) -> Element<'_, Message> {
    container(content)
        .padding(PANE_INSET)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(style::pane)
        .into()
}

/// The terminal's pane: the same look, but only its edge is drawn, see [`PaneFrame`]. The
/// header and the terminal fill what is inside.
fn terminal_pane<'a>(header: Element<'a, Message>, terminal: Element<'a, Message>) -> Element<'a, Message> {
    let header = container(header).width(Length::Fill).style(|_| container::background(style::BASE));
    let content = container(column![header, terminal]).padding(PANE_INSET).width(Length::Fill).height(Length::Fill);
    stack![PaneFrame::new(PANE_INSET), content].width(Length::Fill).height(Length::Fill).into()
}

/// The shell and the folder. The level is in the status bar.
fn pane_header<'a>(workspace: &'a Workspace, tab: &'a Tab) -> Element<'a, Message> {
    let record = &workspace.record;
    let place = record.ssh.as_ref().map_or_else(|| short_path(&record.directory), SshBookmark::label);
    let mut header = row![
        icon(Icon::Terminal, SMALL, FAINT),
        text(&tab.shell).size(SMALL_TEXT_SIZE).color(TEXT),
        container(text(place).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill),
    ];
    if let Some(code) = tab.failed {
        header = header.push(text(format!("ssh failed (exit code {code})")).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    header
    .spacing(7)
    .padding([0, 6])
    .height(HEADER_HEIGHT)
    .align_y(Alignment::Center)
    .into()
}

impl App {
    /// The group colors of each workspace's linked tabs, for the sidebar.
    pub(super) fn linked_workspaces(&self) -> std::collections::HashMap<u64, Vec<u8>> {
        self.workspaces
            .iter()
            .filter_map(|workspace| {
                let mut colors: Vec<u8> = workspace.tabs.iter().flat_map(|tabs| tabs.iter()).filter_map(|tab| self.link_color(tab.id)).collect();
                colors.sort_unstable();
                colors.dedup();
                (!colors.is_empty()).then_some((workspace.record.id, colors))
            })
            .collect()
    }

    fn link_window(&self, id: crate::terminal::TerminalId) -> Option<Element<'_, Message>> {
        let (workspace, tab) = self.locate(id)?;
        let tab = self.workspaces[workspace].tabs.as_ref()?.iter().nth(tab)?;
        let state = LinkState {
            name: tab.numbered_label(),
            me: self.hub.member(id).map(|me| crate::link::MemberView { color: self.link_color(id).unwrap_or(me.color), ..me }),
            peers: self.hub.peers(id),
            candidates: self.link_candidates(id),
            journal: self.hub.journal(),
            error: self.link_error.as_deref(),
        };
        Some(link_dialog(state))
    }

    fn placeholder(&self) -> Element<'_, Message> {
        let Some(workspace) = self.active_workspace() else {
            return center(text("Add a folder to start.").size(TEXT_SIZE).color(MUTED)).into();
        };
        let record = &workspace.record;
        let label = if record.ssh.is_some() { "connect" } else { "open terminal" };
        let open = button(text(label).size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(Message::NewTab);
        let place = record.ssh.as_ref().map_or_else(|| record.directory.display().to_string(), SshBookmark::label);
        let mut lines = column![text(place).size(TEXT_SIZE).color(MUTED), open].spacing(8).align_x(Alignment::Center);
        if record.ssh.is_none() {
            let env = button(text("environment").size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(Message::OpenEnvDialog);
            lines = lines.push(env);
        }
        if let Some(error) = &workspace.error {
            // A long reason, such as one with a command to run, wraps rather than being cut.
            let error = text(error.as_str()).size(TEXT_SIZE).color(ERROR).width(Length::Fill).align_x(text::Alignment::Center);
            lines = lines.push(error).width(Length::Fill).max_width(ERROR_WIDTH);
        }
        center(lines).into()
    }

    /// The tab bar, the terminal and, when open, the file panel.
    fn workspace_content(&self) -> Element<'_, Message> {
        let Some((workspace, tabs)) = self.active_workspace().and_then(|item| Some((item, item.tabs.as_ref()?))) else {
            if !self.own_frame() {
                return pane(self.placeholder());
            }
            let bar = container(window_bar(&self.window)).padding(BAR_PADDING).style(style::chrome);
            return column![bar, pane(self.placeholder())].spacing(GAP).into();
        };
        let local = workspace.record.ssh.is_none();
        let tab = tabs.active();
        // Made anew with each view, so a preview no longer shown holds no selection.
        let held = Held::default();
        let terminal = TerminalView::new(&tab.terminal, self.font_size, self.font, self.scale, self.keyboard_is_free(), self.colors)
            .beside(held.clone());
        let view: Element<'_, Action> = terminal.into();
        let terminal = terminal_pane(pane_header(workspace, tab), view.map(Message::View));
        let mut panes = row![terminal];
        if self.files_open && local {
            let panel = container(pane(file_panel(workspace, &self.folder_programs, self.font, self.scale, &held))).width(self.files_width);
            panes = row![container(panes).width(Length::Fill), handle(Divider::Files), panel];
        }
        let linked = tabs.iter().filter_map(|tab| Some((tab.id, self.link_color(tab.id)?))).collect();
        let frame = self.own_frame().then_some(&self.window);
        let bar = tab_bar(tabs, BarState { local, files_open: self.files_open, renaming: self.renaming.as_ref(), linked, frame });
        column![container(bar).padding(BAR_PADDING).style(style::chrome), container(panes).height(Length::Fill)]
            .spacing(GAP)
            .into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let list = sidebar(
            &self.workspaces,
            &SidebarState {
                active: self.active,
                confirming_removal: self.confirming_removal,
                level_menu: self.level_menu,
                add_form: self.add_form.as_ref(),
                ssh_form: self.ssh_form.as_ref(),
                ssh_key_folders: &self.ssh_key_folders,
                shift: self.shift_held,
                drag: self.slot_drag,
                renaming: self.renaming.as_ref(),
                linked: self.linked_workspaces(),
            },
            self.sidebar_width,
        );
        let main = column![container(self.workspace_content()).height(Length::Fill), status_bar(self.active_workspace(), self.notice.as_deref(), self.keep_awake.is_some(), &self.usage, self.active_terminal().map(crate::terminal::Terminal::id))]
            .spacing(GAP)
            .width(Length::Fill);
        let window: Element<'_, Message> = container(row![list, handle(Divider::Sidebar), main])
            .padding(GAP)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        let find = |id: u64| self.workspaces.iter().find(|item| item.record.id == id);
        let dialog = if self.window.confirming_close {
            let (open, working) = self.open_terminals();
            Some(close_dialog(open, working))
        } else if let Some(approval) = self.approvals.front() {
            Some(approval_dialog(approval, self.approvals.len()))
        } else if let Some(id) = self.link_dialog {
            self.link_window(id)
        } else if let Some(settings) = &self.settings {
            let current = Current {
                shell: self.shell.as_ref(),
                font_family: self.font_family.as_deref(),
                font_size: self.font_size,
                colors: self.colors,
                read_only: &self.sandbox_read_only,
                claude_usage: self.claude_usage,
                folder_programs: &self.folder_programs,
                own_frame: self.own_frame(),
            };
            Some(settings_dialog(settings, current))
        } else if let Some(palette) = &self.palette {
            Some(commands_dialog(palette, &self.commands, &self.shown_commands()))
        } else if let Some((workspace, dialog)) = self.access_dialog.as_ref().and_then(|dialog| Some((find(dialog.workspace)?, dialog))) {
            Some(super::access_view::access_dialog(workspace, dialog))
        } else if let Some(workspace) = self.env_dialog.and_then(find) {
            Some(env_dialog(workspace, &self.env_input, &self.sandbox_read_only))
        } else if let Some((workspace, dialog)) = self.commit_dialog.as_ref().and_then(|dialog| Some((find(dialog.workspace)?, dialog))) {
            Some(commit_dialog(workspace, dialog))
        } else if let Some((workspace, dialog)) = self.branch_dialog.as_ref().and_then(|dialog| Some((find(dialog.workspace)?, dialog))) {
            Some(branch_dialog(workspace, dialog))
        } else if let Some((workspace, dialog)) = self.keys_dialog.as_ref().and_then(|dialog| Some((find(dialog.workspace)?, dialog))) {
            Some(keys_dialog(workspace, dialog))
        } else {
            None
        };
        // The edges stay over dialogs too, as the system's frame would.
        let edges = (self.own_frame() && !self.window.maximized).then(edges);
        match (dialog, edges) {
            (None, None) => window,
            (dialog, edges) => iced::widget::Stack::with_children(std::iter::once(window).chain(dialog).chain(edges)).into(),
        }
    }
}

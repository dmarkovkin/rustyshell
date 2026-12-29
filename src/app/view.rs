//! What the window shows: the sidebar with every terminal on the left, and a card on the right
//! with the top bar, the shown terminal and the file panel beside it.

use iced::widget::{center, column, container, row, stack, text};
use iced::{Alignment, Element, Length};

use super::add_dialogs::{ssh_dialog, workspace_dialog};
use super::commands_view::commands_dialog;
use super::env_dialog::env_dialog;
use super::file_panel::{PanelState, file_panel};
use super::shell_menu::sudo_window;
use super::git_dialogs::{branch_dialog, commit_dialog, keys_dialog, push_question};
use super::pane_frame::{HAIRLINE, PaneFrame};
use super::groups::ItemMenu;
use super::level_menu::{Place, Popup, level_question};
use super::link_view::{LinkState, approval_dialog, link_dialog};
use super::settings_view::{Current, settings_dialog};
use super::modal::side;
use super::sidebar::{SidebarState, sidebar};
use super::resize::{Divider, handle};
use super::style::{self, ERROR, MUTED, TEXT_SIZE};
use super::top_bar::{BAR_HEIGHT, BarState, top_bar};
use super::window_frame::{close_dialog, edges};
use super::{App, Message};
use super::ports_view::ports_dialog;
use super::remote_view::remote_panel;
use crate::ssh::SshBookmark;
use crate::preview::selection::Held;
use crate::terminal::view::{Action, TerminalView};

/// The space around the sidebar and the card, and between the card's parts.
pub const GAP: f32 = 6.0;
/// Keeps the card's content, whose rows are square, clear of its round corners.
pub const PANE_INSET: f32 = 4.0;
/// How wide a workspace's error may run before it wraps.
const ERROR_WIDTH: f32 = 560.0;

/// A part of the card that does not fill itself, unlike the terminal.
fn filled(content: Element<'_, Message>) -> Element<'_, Message> {
    container(content).width(Length::Fill).height(Length::Fill).style(|_| container::background(style::BASE)).into()
}

impl App {
    /// The group color of each linked tab, for the sidebar.
    pub(super) fn linked_tabs(&self) -> std::collections::HashMap<crate::terminal::TerminalId, u8> {
        let tabs = self.workspaces.iter().filter_map(|workspace| workspace.tabs.as_ref()).flat_map(crate::tabs::Tabs::iter);
        tabs.filter_map(|tab| Some((tab.id, self.link_color(tab.id)?))).collect()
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
        let label = if record.ssh.is_some() { "Connect" } else { "Open terminal" };
        let open = side(label, Message::NewTab);
        let place = record.ssh.as_ref().map_or_else(|| record.directory.display().to_string(), SshBookmark::label);
        let mut lines = column![text(place).size(TEXT_SIZE).color(MUTED), open].spacing(8).align_x(Alignment::Center);
        if record.ssh.is_none() {
            lines = lines.push(side("Environment", Message::OpenEnvDialog));
        }
        if let Some(error) = &workspace.error {
            // A long reason, such as one with a command to run, wraps rather than being cut.
            let error = text(error.as_str()).size(TEXT_SIZE).color(ERROR).width(Length::Fill).align_x(text::Alignment::Center);
            lines = lines.push(error).width(Length::Fill).max_width(ERROR_WIDTH);
        }
        center(lines).into()
    }

    /// The terminal and, when open, the file panel, or how to start when no terminal runs. Also
    /// the gap between the two, as the card's frame draws it. Menus drop while it is `free` of
    /// dialogs.
    fn workspace_content(&self, free: bool) -> (Element<'_, Message>, Option<(f32, f32)>) {
        let Some(workspace) = self.active_workspace() else { return (filled(self.placeholder()), None) };
        // A server's files show also while no terminal is connected to it.
        let remote = workspace.remote.as_ref().filter(|remote| remote.open);
        // Made anew with each view, so a preview no longer shown holds no selection.
        let held = Held::default();
        let terminal = match &workspace.tabs {
            Some(tabs) => {
                let terminal = TerminalView::new(&tabs.active().terminal, self.font_size, self.font, self.scale, self.keyboard_is_free(), self.colors)
                    .beside(held.clone())
                    .opening(workspace.record.ssh.is_none());
                let view: Element<'_, Action> = terminal.into();
                view.map(Message::View)
            }
            None if remote.is_some() => filled(self.placeholder()),
            None => return (filled(self.placeholder()), None),
        };
        // The first of a row also without a panel, so that the terminal stays the same widget when
        // one opens: it knows of the keys held down.
        let terminal = container(terminal).width(Length::Fill);
        if !self.shows_panel(workspace) {
            return (row![terminal].into(), None);
        }
        let panel = match remote {
            Some(remote) => remote_panel(remote, self.font, self.scale, free, &held),
            None => file_panel(workspace, PanelState { programs: &self.folder_programs, font: self.font, scale: self.scale, free }, &held),
        };
        let panel = container(filled(panel)).width(self.files_width);
        let content = row![terminal, handle(Divider::Files), panel];
        (content.into(), Some((PANE_INSET + self.files_width, GAP)))
    }

    /// The card: its frame is only drawn where nothing else is, see [`PaneFrame`]. Menus drop
    /// from its bar while it is `free` of dialogs.
    fn card<'a>(&'a self, popup: Option<Popup<'a>>, free: bool) -> Element<'a, Message> {
        let (body, gap) = self.workspace_content(free);
        let bar = top_bar(BarState {
            workspace: self.active_workspace(),
            files_open: self.active_workspace().is_some_and(|workspace| self.shows_panel(workspace)),
            popup,
            shells: self.shell_menu.as_deref().filter(|_| free),
            notice: self.notice.as_deref(),
            frame: self.own_frame().then_some(&self.window),
        });
        let body = container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(iced::Padding { top: HAIRLINE, right: PANE_INSET, bottom: PANE_INSET, left: PANE_INSET });
        stack![PaneFrame { inset: PANE_INSET, bar: BAR_HEIGHT, gap }, column![bar, body]].width(Length::Fill).height(Length::Fill).into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        self.apply_look();
        let find = |id: u64| self.workspaces.iter().find(|item| item.record.id == id);
        let dialog = if self.window.confirming_close {
            let (open, working) = self.open_terminals();
            Some(close_dialog(open, working, self.copying()))
        } else if let Some(approval) = self.approvals.front() {
            Some(approval_dialog(approval, self.approvals.len()))
        } else if let Some((workspace, level)) = self.level_change.and_then(|(id, level)| Some((find(id)?, level))) {
            Some(level_question(workspace, level))
        } else if let Some(workspace) = self.push_question.and_then(find) {
            Some(push_question(workspace))
        } else if let Some(problem) = self.sudo_problem {
            Some(sudo_window(problem))
        } else if let Some(id) = self.link_dialog {
            self.link_window(id)
        } else if let Some(settings) = &self.settings {
            let current = Current {
                shell: self.shell.as_ref(),
                theme: self.theme,
                font: self.font,
                font_family: self.font_family.as_deref(),
                font_size: self.font_size,
                colors: self.colors,
                own_colors: self.own_colors,
                desktop_light: self.desktop_light,
                read_only: &self.sandbox_read_only,
                claude_usage: self.claude_usage,
                folder_programs: &self.folder_programs,
                own_frame: self.own_frame(),
            };
            Some(settings_dialog(settings, current))
        } else if let Some(palette) = &self.palette {
            Some(commands_dialog(palette, &self.commands, &self.found()))
        } else if let Some(workspace) = self.env_dialog.and_then(find) {
            Some(env_dialog(workspace, &self.env_input, &self.sandbox_read_only))
        } else if let Some((workspace, dialog)) = self.commit_dialog.as_ref().and_then(|dialog| Some((find(dialog.workspace)?, dialog))) {
            Some(commit_dialog(workspace, dialog))
        } else if let Some((workspace, dialog)) = self.branch_dialog.as_ref().and_then(|dialog| Some((find(dialog.workspace)?, dialog))) {
            Some(branch_dialog(workspace, dialog))
        } else if let Some((workspace, dialog)) = self.keys_dialog.as_ref().and_then(|dialog| Some((find(dialog.workspace)?, dialog))) {
            Some(keys_dialog(workspace, dialog))
        } else if let Some((workspace, dialog)) = self.ports_dialog.as_ref().and_then(|dialog| Some((find(dialog.workspace)?, dialog))) {
            Some(ports_dialog(workspace, dialog))
        } else if let Some(form) = &self.add_form {
            Some(workspace_dialog(form))
        } else {
            self.ssh_form.as_ref().map(|form| ssh_dialog(form, &self.ssh_key_folders, form.editing.and_then(find)))
        };
        // What drops from a button lies over everything, so it waits while a window is open.
        let free = dialog.is_none();
        let popup = self.popup().filter(|_| free);
        let beside = |place: Place| popup.filter(|(_, at)| *at == place).map(|(popup, _)| popup);
        let list = sidebar(
            &self.workspaces,
            &SidebarState {
                active: self.active,
                shown: self.active_terminal().map(crate::terminal::Terminal::id),
                confirming_removal: self.confirming_removal,
                popup: beside(Place::Sidebar),
                group_menu: match self.item_menu {
                    Some(ItemMenu::Group(id)) if free => Some(id),
                    _ => None,
                },
                groups: &self.groups,
                now: crate::usage::now(),
                shift: self.shift_held,
                drag: self.slot_drag,
                renaming: self.renaming.as_ref(),
                linked: self.linked_tabs(),
                usage: &self.usage,
                awake: self.keep_awake.is_some(),
            },
            self.sidebar_width,
        );
        let window: Element<'_, Message> = container(row![list, handle(Divider::Sidebar), self.card(beside(Place::TopBar), free)])
            .padding(GAP)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        // The edges stay over dialogs too, as the system's frame would.
        let edges = (self.own_frame() && !self.window.maximized).then(edges);
        match (dialog, edges) {
            (None, None) => window,
            (dialog, edges) => iced::widget::Stack::with_children(std::iter::once(window).chain(dialog).chain(edges)).into(),
        }
    }
}

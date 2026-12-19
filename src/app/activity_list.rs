//! The sidebar's view of every terminal: which ask the user something, which are working and
//! which are done.

use std::time::Instant;

use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};

use super::icons::{Icon, SMALL, icon};
use super::sidebar::heading;
use super::style::{self, FAINT, MUTED, SMALL_TEXT_SIZE, Status, TEXT_SIZE};
use super::{App, Message, Tab, Workspace};
use crate::graph::age;
use crate::terminal::TerminalId;

fn entry<'a>(workspace: &'a Workspace, tab: &'a Tab, now: Instant) -> Element<'a, Message> {
    let marker = container(style::status_dot(tab.status())).center(SMALL);
    let since = age(now.saturating_duration_since(tab.since).as_secs() as i64);
    let label = row![
        marker,
        text(workspace.record.name.as_str()).size(TEXT_SIZE).wrapping(text::Wrapping::None),
        container(text(format!("· {}", tab.numbered_label())).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None))
            .clip(true)
            .width(Length::Fill),
        text(since).size(SMALL_TEXT_SIZE).color(FAINT),
    ]
    .spacing(7)
    .align_y(Alignment::Center);
    button(label).padding([4, 8]).width(Length::Fill).style(style::item(false)).on_press(Message::FocusTab(tab.id)).into()
}

fn group<'a>(title: String, color: iced::Color, items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let mut list = column![container(text(title).size(SMALL_TEXT_SIZE).color(color)).padding([4, 14])];
    for item in items {
        list = list.push(container(item).padding([0, 6]));
    }
    list.into()
}

/// The terminals of every open workspace: those that ask first, then the working ones, then
/// those done with output not yet looked at.
pub fn activity(workspaces: &[Workspace]) -> Element<'_, Message> {
    let now = Instant::now();
    let tabs = || workspaces.iter().flat_map(|workspace| workspace.tabs.iter().flat_map(|tabs| tabs.iter()).map(move |tab| (workspace, tab)));
    let of = |status: Status| -> Vec<_> { tabs().filter(|(_, tab)| tab.status() == status).map(|(workspace, tab)| entry(workspace, tab, now)).collect() };
    let (waiting, working, unseen, idle) = (of(Status::Waiting), of(Status::Busy), of(Status::Unseen), of(Status::Idle));
    let mut list = column![].spacing(2);
    if waiting.is_empty() && working.is_empty() && unseen.is_empty() && idle.is_empty() {
        list = list.push(container(text("No terminals are open.").size(SMALL_TEXT_SIZE).color(FAINT)).padding([4, 14]));
    }
    if !waiting.is_empty() {
        list = list.push(group(format!("Waiting for you {}", waiting.len()), style::status_color(Status::Waiting), waiting));
    }
    if !working.is_empty() {
        list = list.push(group(format!("Working {}", working.len()), style::status_color(Status::Busy), working));
    }
    if !unseen.is_empty() {
        list = list.push(group(format!("New output {}", unseen.len()), style::status_color(Status::Unseen), unseen));
    }
    if !idle.is_empty() {
        list = list.push(group(format!("Idle {}", idle.len()), MUTED, idle));
    }
    let clock = container(icon(Icon::Clock, SMALL, FAINT)).padding([0, 6]);
    column![heading("Activity", Some(clock.into())), scrollable(list).height(Length::Fill)].into()
}

impl App {
    /// Shows a terminal from the activity list, whichever workspace it belongs to.
    pub(super) fn focus_tab(&mut self, id: TerminalId) {
        let Some((workspace, tab)) = self.locate(id) else { return };
        if self.active != Some(workspace) {
            self.select_workspace(workspace);
        }
        if let Some(tabs) = self.active_tabs_mut() {
            tabs.select(tab);
        }
        self.sync_visibility();
    }
}

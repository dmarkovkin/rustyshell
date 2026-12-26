//! The ports a bookmark forwards: the window that lists them, and what opens and closes them.
//!
//! A port listens once, so of a bookmark's terminals one carries it. On Unix a running `ssh` can
//! be told of a new port; elsewhere it opens with the next connection.

use std::path::PathBuf;

use iced::widget::{Id, column, container, operation, row, text};
use iced::{Alignment, Element, Length, Task};

use super::icons::{Icon, row_button, row_tool};
use super::modal::{beside, choice, error, field, footer, hint, modal, named, parts, side, title};
use super::style::{self, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE};
use super::{App, Message, Workspace};
use crate::ports::{Direction, Forward};
use crate::terminal::TerminalId;

const WIDTH: f32 = 560.0;
/// The height of the ports before they scroll.
const LIST_HEIGHT: f32 = 260.0;
pub const OPEN: &str = "Open in the browser";
pub const LATER: &str = "with the next connection";

#[derive(Debug, Clone)]
pub enum PortsMessage {
    Open(u64),
    Direction(Direction),
    Changed(String),
    Add,
    /// Takes away a port by its place in the list.
    Remove(usize),
    Browse(String),
    /// `ssh` was asked to open a port at a running terminal.
    Opened { terminal: TerminalId, forward: Forward, result: Result<(), String> },
    Closed(Result<(), String>),
}

pub struct PortsDialog {
    pub workspace: u64,
    pub direction: Direction,
    pub text: String,
    pub error: Option<String>,
}

pub fn port_input_id() -> Id {
    Id::new("port")
}

impl Workspace {
    /// Whether one of its connected terminals carries a port.
    pub(super) fn carries(&self, forward: &Forward) -> bool {
        self.tabs.iter().flat_map(|tabs| tabs.iter()).any(|tab| tab.failed.is_none() && tab.ports.contains(forward))
    }

    /// The bookmark's ports nobody carries.
    pub(super) fn missing_ports(&self) -> Vec<Forward> {
        let forwards = self.record.ssh.iter().flat_map(|bookmark| &bookmark.forwards);
        forwards.filter(|forward| !self.carries(forward)).cloned().collect()
    }
}

impl App {
    pub(super) fn ports_message(&mut self, message: PortsMessage) -> Task<Message> {
        match message {
            PortsMessage::Open(workspace) => {
                self.close_forms();
                let Some(index) = self.workspaces.iter().position(|item| item.record.id == workspace && item.record.ssh.is_some()) else { return Task::none() };
                self.ports_dialog = Some(PortsDialog { workspace, direction: Direction::Local, text: String::new(), error: None });
                self.open_missing_ports(index);
                return operation::focus(port_input_id());
            }
            PortsMessage::Direction(direction) => {
                if let Some(dialog) = &mut self.ports_dialog {
                    dialog.direction = direction;
                    dialog.error = None;
                }
                return operation::focus(port_input_id());
            }
            PortsMessage::Changed(text) => {
                if let Some(dialog) = &mut self.ports_dialog {
                    dialog.text = text;
                    dialog.error = None;
                }
            }
            PortsMessage::Add => self.add_port(),
            PortsMessage::Remove(place) => self.remove_port(place),
            PortsMessage::Browse(address) => self.notice = crate::opener::open_link(&address).err().map(|error| format!("Cannot open {address}: {error}")),
            PortsMessage::Opened { terminal, forward, result } => {
                if let Err(error) = result {
                    if let Some((workspace, tab)) = self.locate(terminal)
                        && let Some(tabs) = &mut self.workspaces[workspace].tabs
                    {
                        tabs.get_mut(tab).ports.retain(|port| *port != forward);
                    }
                    self.port_failed(format!("{} is not open: {error}", forward.listens()));
                }
            }
            PortsMessage::Closed(result) => {
                if let Err(error) = result {
                    self.port_failed(error);
                }
            }
        }
        Task::none()
    }

    /// Tells why a port did not open, where the user looks.
    fn port_failed(&mut self, error: String) {
        match &mut self.ports_dialog {
            Some(dialog) => dialog.error = Some(error),
            None => self.notice = Some(error),
        }
    }

    /// The bookmark whose window is open.
    fn ports_workspace(&self) -> Option<usize> {
        let id = self.ports_dialog.as_ref()?.workspace;
        self.workspaces.iter().position(|item| item.record.id == id)
    }

    fn add_port(&mut self) {
        let Some(index) = self.ports_workspace() else { return };
        let (Some(dialog), Some(bookmark)) = (&mut self.ports_dialog, &mut self.workspaces[index].record.ssh) else { return };
        let forward = match Forward::parse(dialog.direction, &dialog.text) {
            Ok(forward) => forward,
            Err(error) => {
                dialog.error = Some(error);
                return;
            }
        };
        if let Some(other) = bookmark.forwards.iter().find(|other| other.same_place(&forward)) {
            dialog.error = Some(format!("{} is in the list already.", other.listens()));
            return;
        }
        dialog.text.clear();
        dialog.error = None;
        bookmark.forwards.push(forward);
        self.save();
        self.open_missing_ports(index);
    }

    fn remove_port(&mut self, place: usize) {
        let Some(index) = self.ports_workspace() else { return };
        let Some(bookmark) = &mut self.workspaces[index].record.ssh else { return };
        if place >= bookmark.forwards.len() {
            return;
        }
        let forward = bookmark.forwards.remove(place);
        let bookmark = bookmark.clone();
        self.save();
        let mut sockets = Vec::new();
        for tab in self.workspaces[index].tabs.iter_mut().flat_map(|tabs| tabs.iter_mut()).filter(|tab| tab.ports.contains(&forward)) {
            // Without a socket the port stays open as long as the terminal.
            if let Some(socket) = tab.socket.clone().filter(|socket| socket.exists()) {
                tab.ports.retain(|port| *port != forward);
                sockets.push(socket);
            }
        }
        for socket in sockets {
            let (bookmark, forward) = (bookmark.clone(), forward.clone());
            let close = move || bookmark.change_port(&socket, &forward, false);
            self.defer(crate::background::task(close, |result| Message::Ports(PortsMessage::Closed(result))));
        }
    }

    /// Has a connected terminal carry the ports nobody does: new ones, and those of a terminal
    /// that closed.
    pub(super) fn open_missing_ports(&mut self, index: usize) {
        let missing = self.workspaces[index].missing_ports();
        let Some(bookmark) = self.workspaces[index].record.ssh.clone().filter(|_| !missing.is_empty()) else { return };
        let there = |socket: &PathBuf| socket.exists();
        let tabs = self.workspaces[index].tabs.iter_mut().flat_map(|tabs| tabs.iter_mut());
        let Some((tab, socket)) = tabs.filter(|tab| tab.failed.is_none()).find_map(|tab| tab.socket.clone().filter(there).map(|socket| (tab, socket))) else { return };
        let terminal = tab.id;
        tab.ports.extend(missing.iter().cloned());
        for forward in missing {
            let (bookmark, socket, asked) = (bookmark.clone(), socket.clone(), forward.clone());
            let open = move || bookmark.change_port(&socket, &asked, true);
            self.defer(crate::background::task(open, move |result| Message::Ports(PortsMessage::Opened { terminal, forward, result })));
        }
    }
}

fn port_row<'a>(workspace: &Workspace, place: usize, forward: &Forward) -> Element<'a, Message> {
    let open = workspace.carries(forward);
    let color = if open { TEXT } else { MUTED };
    let words = |words: String, color| text(words).size(TEXT_SIZE).color(color).wrapping(text::Wrapping::None);
    let place_there = if forward.direction == Direction::Remote { "server " } else { "" };
    let option = container(text(forward.direction.option()).size(SMALL_TEXT_SIZE).color(FAINT)).width(22);
    let route = row![words(format!("{place_there}{}", forward.listens()), color), words("→".to_owned(), FAINT), words(forward.leads(), color)].spacing(7);
    let mut line = row![option, container(route).clip(true).width(Length::Fill)].spacing(8).align_y(Alignment::Center);
    if !open {
        line = line.push(text(LATER).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None));
    } else if let Some(address) = forward.address() {
        line = line.push(row_tool(Icon::External, OPEN, MUTED, Message::Ports(PortsMessage::Browse(address))));
    }
    line.push(row_button(Icon::Minus, FAINT, Message::Ports(PortsMessage::Remove(place)))).into()
}

pub fn ports_dialog<'a>(workspace: &'a Workspace, dialog: &'a PortsDialog) -> Element<'a, Message> {
    let forwards = workspace.record.ssh.iter().flat_map(|bookmark| &bookmark.forwards);
    let rows: Vec<_> = forwards.enumerate().map(|(place, forward)| port_row(workspace, place, forward)).collect();
    let list = (!rows.is_empty()).then(|| container(style::scroll(column(rows).spacing(2))).max_height(LIST_HEIGHT));
    let directions = Direction::ALL.map(|direction| choice(direction.label(), direction == dialog.direction, Message::Ports(PortsMessage::Direction(direction))));
    let input = field(dialog.direction.example(), &dialog.text)
        .id(port_input_id())
        .on_input(|text| Message::Ports(PortsMessage::Changed(text)))
        .on_submit(Message::Ports(PortsMessage::Add));
    let add = column![style::segments(row(directions).spacing(2)), beside(input, [side("Add", Message::Ports(PortsMessage::Add))])].spacing(6);
    let body = column![title("Forwarded ports", &workspace.record.name)].push(list).push(named("New port", add));
    let note = dialog.error.as_deref().map_or_else(|| hint(dialog.direction.summary()), error);
    modal(parts(body, footer(note, row![])), WIDTH)
}

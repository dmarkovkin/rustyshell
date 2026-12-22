//! Draws the settings of what a workspace's sandbox may reach, which drop from its shield.

use std::path::Path;

use iced::widget::{column, container, row, text};
use iced::{Alignment, Element, Font, Length};

use super::access::{AccessDialog, AccessMessage};
use super::icons::{Icon, row_button};
use super::modal::{beside, choice, error, field, footer, hint, main, parts, side, title};
use super::style::{self, BRIGHT, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT_SIZE};
use super::{Message, Workspace};
use crate::sandbox::Isolation;

const WIDTH: f32 = 620.0;
/// The height of the settings before they scroll.
const BODY_HEIGHT: f32 = 420.0;

fn send(message: AccessMessage) -> Message {
    Message::Access(message)
}

fn section<'a>(title: &'a str, about: &'a str) -> Element<'a, Message> {
    column![text(title).size(TEXT_SIZE).color(BRIGHT), hint(about)].spacing(2).into()
}

/// Whether the sandbox gets something at all.
fn switch<'a>(on: bool, message: fn(bool) -> AccessMessage) -> Element<'a, Message> {
    style::segments(row![choice("Off", !on, send(message(false))), choice("On", on, send(message(true)))].spacing(2))
}

fn docker_section<'a>(workspace: &'a Workspace, dialog: &'a AccessDialog) -> Element<'a, Message> {
    let on = workspace.record.access.docker;
    let mut items = column![
        section(
            "Docker",
            "Terminals get a Docker socket that checks every request. Containers mount only the project folder and \
             the writable folders below, each whole, and run without privileges, devices or the host's namespaces. \
             The sandbox sees and controls only the containers, volumes and networks it made; images are shared \
             with your Docker. Containers have network, and files they write in the project can belong to root.",
        ),
        switch(on, AccessMessage::Docker),
    ]
    .spacing(8);
    if on && workspace.record.isolation == Isolation::Offline {
        items = items.push(error("Offline workspaces do not get Docker: containers have network."));
    } else if on {
        let status = match &dialog.daemon {
            Ok(socket) => text(format!("Docker is at {}.", socket.display())).color(FAINT),
            Err(error) => text(error.as_str()).color(ERROR),
        };
        items = items.push(status.size(SMALL_TEXT_SIZE));
    }
    items.into()
}

fn folder_row(folder: &Path) -> Element<'_, Message> {
    let remove = row_button(Icon::Minus, FAINT, send(AccessMessage::RemovePath(folder.to_path_buf())));
    row![container(text(folder.display().to_string()).size(SMALL_TEXT_SIZE).font(Font::MONOSPACE).color(MUTED)).width(Length::Fill), remove]
        .align_y(Alignment::Center)
        .into()
}

fn folders_section<'a>(workspace: &'a Workspace, dialog: &'a AccessDialog) -> Element<'a, Message> {
    let list = column(workspace.record.access.writable.iter().map(|folder| folder_row(folder))).spacing(2);
    let input = field("~/data or /srv/cache", &dialog.path)
        .font(Font::MONOSPACE)
        .on_input(|value| send(AccessMessage::Path(value)))
        .on_submit(send(AccessMessage::AddPath));
    column![
        section(
            "Writable folders",
            "The sandbox can change these as it changes the project, at the same paths. The folders that cannot be \
             a project are refused here too, and so are credentials. A folder shared with a workspace that has \
             network lets an offline one pass data out.",
        ),
        list,
        beside(input, [side("Browse…", send(AccessMessage::BrowsePath)), side("Add", send(AccessMessage::AddPath))]),
    ]
    .spacing(8)
    .into()
}

fn block_row(block: String) -> Element<'static, Message> {
    let remove = row_button(Icon::Minus, FAINT, send(AccessMessage::RemoveBlock(block.clone())));
    row![container(text(block).size(SMALL_TEXT_SIZE).font(Font::MONOSPACE).color(MUTED)).width(Length::Fill), remove]
        .align_y(Alignment::Center)
        .into()
}

/// Only Windows sandboxes keep the local network out: a Linux one shares the host's network.
fn local_network_section(workspace: &Workspace) -> Option<Element<'_, Message>> {
    if !cfg!(windows) {
        return None;
    }
    let on = workspace.record.access.local_network;
    let mut items = column![
        section(
            "Local network",
            "Off, the sandbox reaches the internet but not the machines of your local network, such as a \
             database or a printer there, nor servers on this computer's own addresses. On, it reaches them, and \
             they can connect to servers it runs, as far as Windows Firewall lets them. Localhost is set \
             apart, below. Blocked addresses stay closed either way.",
        ),
        switch(on, AccessMessage::LocalNetwork),
    ]
    .spacing(8);
    if on && workspace.record.isolation == Isolation::Offline {
        items = items.push(hint("Offline workspaces reach no network anyway."));
    }
    Some(items.into())
}

/// Only Windows sandboxes keep this computer's loopback address out: a Linux one shares the
/// host's network.
fn localhost_section(workspace: &Workspace) -> Option<Element<'_, Message>> {
    if !cfg!(windows) {
        return None;
    }
    let on = workspace.record.access.localhost;
    let mut items = column![
        section(
            "Localhost",
            "Off, the sandbox cannot connect to servers on this computer at localhost or 127.0.0.1, such as a \
             model server or a database you run here. On, it reaches them, and they can connect to servers it \
             runs. The local network does not open this, and blocked addresses do not close it.",
        ),
        switch(on, AccessMessage::Localhost),
    ]
    .spacing(8);
    if on && workspace.record.isolation == Isolation::Offline {
        items = items.push(hint("Offline workspaces reach no network anyway."));
    }
    Some(items.into())
}

/// Only Windows sandboxes filter their network. Elsewhere the section shows only to take back
/// what was listed, as such a sandbox does not start.
fn blocked_section<'a>(workspace: &'a Workspace, dialog: &'a AccessDialog) -> Option<Element<'a, Message>> {
    let blocked = &workspace.record.access.blocked;
    if !cfg!(windows) && blocked.is_empty() {
        return None;
    }
    let list = column(blocked.iter().map(|block| block_row(block.to_string()))).spacing(2);
    let mut items = column![
        section(
            "Blocked addresses",
            "The sandbox cannot connect to these, though it has network: an address or a block, ports, or both, \
             as 203.0.113.7, 10.0.0.0/8, 10.0.0.0/8 tcp:5432 or tcp:25. Names such as example.com cannot be \
             blocked, as their addresses change. The local network is closed to Windows sandboxes already.",
        ),
        list,
    ]
    .spacing(8);
    if cfg!(windows) {
        let input = field("203.0.113.7 or 10.0.0.0/8 tcp:5432", &dialog.block)
            .font(Font::MONOSPACE)
            .on_input(|value| send(AccessMessage::Block(value)))
            .on_submit(send(AccessMessage::AddBlock));
        items = items.push(beside(input, [side("Add", send(AccessMessage::AddBlock))]));
    } else {
        items = items.push(error(crate::sandbox::BLOCKS_NEED_WINDOWS));
    }
    if workspace.record.isolation == Isolation::Offline {
        items = items.push(hint("Offline workspaces reach no address anyway."));
    }
    Some(items.into())
}

pub fn access_dialog<'a>(workspace: &'a Workspace, dialog: &'a AccessDialog) -> Element<'a, Message> {
    let sections = column![docker_section(workspace, dialog), folders_section(workspace, dialog)]
        .push(local_network_section(workspace))
        .push(localhost_section(workspace))
        .push(blocked_section(workspace, dialog))
        .spacing(18)
        .padding(iced::Padding { right: 12.0, ..iced::Padding::ZERO });
    let body = column![title("Access", &workspace.record.name)]
        .push(dialog.error.as_deref().map(error))
        .push(container(style::scroll(sections)).max_height(BODY_HEIGHT));
    // A sandbox is built when it starts: one running now has neither the Docker socket nor the
    // folders added since, and nothing inside tells it why.
    let last = if dialog.changed && workspace.tabs.is_some() {
        let warning = error("The terminals running now still have the access they started with.");
        footer(warning, row![main("Restart terminals", send(AccessMessage::Restart))])
    } else {
        let about = "New terminals get what is set here. Turning Docker off, or taking a folder back from Docker, \
                     applies at once; running terminals keep the folders they have until they restart.";
        footer(hint(about), row![])
    };
    container(parts(body, last)).width(WIDTH).padding(1).into()
}

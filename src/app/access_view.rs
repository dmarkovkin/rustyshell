//! Draws the settings of what a workspace's sandbox may reach, which drop from its shield.

use std::path::Path;

use iced::widget::{button, column, container, row, text, text_input};
use iced::{Alignment, Element, Font, Length};

use super::access::{AccessDialog, AccessMessage};
use super::icons::{Icon, row_button};
use super::style::{self, BRIGHT, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE};
use super::{Message, Workspace};
use crate::sandbox::Isolation;

const WIDTH: f32 = 620.0;
const MAX_HEIGHT: f32 = 560.0;

fn send(message: AccessMessage) -> Message {
    Message::Access(message)
}

fn section<'a>(title: &'a str, hint: &'a str) -> Element<'a, Message> {
    column![text(title).size(TEXT_SIZE).color(BRIGHT), text(hint).size(SMALL_TEXT_SIZE).color(FAINT)].spacing(2).into()
}

fn choice<'a>(label: &'a str, chosen: bool, message: AccessMessage) -> Element<'a, Message> {
    button(text(label).size(SMALL_TEXT_SIZE)).padding([4, 10]).style(style::choice(chosen)).on_press(send(message)).into()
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
        style::segments(row![choice("off", !on, AccessMessage::Docker(false)), choice("on", on, AccessMessage::Docker(true))].spacing(2)),
    ]
    .spacing(8);
    if on && workspace.record.isolation == Isolation::Offline {
        items = items.push(text("Offline workspaces do not get Docker: containers have network.").size(SMALL_TEXT_SIZE).color(ERROR));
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
    let input = text_input("~/data or /srv/cache", &dialog.path)
        .size(TEXT_SIZE)
        .padding(6)
        .font(Font::MONOSPACE)
        .style(style::input)
        .on_input(|value| send(AccessMessage::Path(value)))
        .on_submit(send(AccessMessage::AddPath));
    let browse = button(text("…").size(TEXT_SIZE)).padding([6, 10]).style(style::plain).on_press(send(AccessMessage::BrowsePath));
    let add = button(text("add").size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(send(AccessMessage::AddPath));
    column![
        section(
            "Writable folders",
            "The sandbox can change these as it changes the project, at the same paths. The folders that cannot be \
             a project are refused here too, and so are credentials. A folder shared with a workspace that has \
             network lets an offline one pass data out.",
        ),
        list,
        row![input, browse, add].spacing(4).align_y(Alignment::Center),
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
        style::segments(row![choice("off", !on, AccessMessage::LocalNetwork(false)), choice("on", on, AccessMessage::LocalNetwork(true))].spacing(2)),
    ]
    .spacing(8);
    if on && workspace.record.isolation == Isolation::Offline {
        items = items.push(text("Offline workspaces reach no network anyway.").size(SMALL_TEXT_SIZE).color(FAINT));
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
        style::segments(row![choice("off", !on, AccessMessage::Localhost(false)), choice("on", on, AccessMessage::Localhost(true))].spacing(2)),
    ]
    .spacing(8);
    if on && workspace.record.isolation == Isolation::Offline {
        items = items.push(text("Offline workspaces reach no network anyway.").size(SMALL_TEXT_SIZE).color(FAINT));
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
        let input = text_input("203.0.113.7 or 10.0.0.0/8 tcp:5432", &dialog.block)
            .size(TEXT_SIZE)
            .padding(6)
            .font(Font::MONOSPACE)
            .style(style::input)
            .on_input(|value| send(AccessMessage::Block(value)))
            .on_submit(send(AccessMessage::AddBlock));
        let add = button(text("add").size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(send(AccessMessage::AddBlock));
        items = items.push(row![input, add].spacing(4).align_y(Alignment::Center));
    } else {
        items = items.push(text(crate::sandbox::BLOCKS_NEED_WINDOWS).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    if workspace.record.isolation == Isolation::Offline {
        items = items.push(text("Offline workspaces reach no address anyway.").size(SMALL_TEXT_SIZE).color(FAINT));
    }
    Some(items.into())
}

pub fn access_dialog<'a>(workspace: &'a Workspace, dialog: &'a AccessDialog) -> Element<'a, Message> {
    let close = row_button(Icon::Close, MUTED, Message::Escape);
    let title = row![
        text("Access").size(TEXT_SIZE).color(TEXT),
        container(text(workspace.record.name.as_str()).size(TEXT_SIZE).color(FAINT)).width(Length::Fill),
        close,
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let body = column![docker_section(workspace, dialog), folders_section(workspace, dialog)].push(local_network_section(workspace))
        .push(localhost_section(workspace))
        .push(blocked_section(workspace, dialog))
        .spacing(18);
    let mut items = column![title].spacing(12);
    if let Some(error) = &dialog.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    let hint = "New terminals get what is set here. Turning Docker off, or taking a folder back from Docker, \
                applies at once; running terminals keep the folders they have until they restart.";
    let mut items = items
        .push(style::scroll(body.padding(iced::Padding { right: 12.0, ..Default::default() })).height(Length::Shrink))
        .push(text(hint).size(SMALL_TEXT_SIZE).color(FAINT));
    // A sandbox is built when it starts: one running now has neither the Docker socket nor the
    // folders added since, and nothing inside tells it why.
    if dialog.changed && workspace.tabs.is_some() {
        let warning = text("The terminals running now still have the access they started with.").size(SMALL_TEXT_SIZE).color(ERROR);
        let restart = button(text("restart terminals").size(SMALL_TEXT_SIZE)).padding([4, 10]).style(style::plain).on_press(send(AccessMessage::Restart));
        items = items.push(row![container(warning).width(Length::Fill), restart].spacing(8).align_y(Alignment::Center));
    }
    container(items).width(WIDTH).max_height(MAX_HEIGHT).padding(16).into()
}

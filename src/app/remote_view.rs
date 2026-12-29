//! How the file panel of a bookmark looks: the server's folders, the chosen file, and a quiet
//! line at the bottom about what is being copied.

use std::sync::atomic::Ordering;

use iced::widget::{button, column, container, progress_bar, row, text, text_input};
use iced::{Alignment, Element, Font, Length};

use super::file_panel::{BORDER, MENU_WIDTH, notice, preview, search_bar};
use super::icons::{Icon, SMALL, icon, icon_button, row_button, tool, tool_id};
use super::list_view::ListView;
use super::modal::side;
use super::popover::popover;
use super::remote::{Link, RemoteMessage, RemotePanel, Stage, Transfer, path_input_id, size_words};
use super::style::{self, ACCENT, ERROR, FAINT, LINE, MUTED, SMALL_TEXT_SIZE, SURFACE, TEXT_SIZE};
use super::Message;
use super::forms::key_label;
use crate::preview::lines::TEXT_INSET;
use crate::preview::selection::Held;
use crate::ssh_agent::Offer;

pub const DOWNLOAD: &str = "Download";
pub const UPLOAD: &str = "Upload here";
pub const UP: &str = "Folder above";
pub const FILES: &str = "Files…";
pub const FOLDER: &str = "Folder…";
pub const REPLACE: &str = "Replace";
pub const SKIP: &str = "Skip";
pub const TURN_ON: &str = "Turn on ssh-agent";
pub const CONNECT: &str = "Connect";
pub const RECONNECT: &str = "Reconnect";
pub const DISCONNECT: &str = "Disconnect";
/// The same while files are copied, which it ends.
pub const DISCONNECT_COPYING: &str = "Disconnect and stop copying";
pub const PATH: &str = "remote:path";
const BAR: f32 = 3.0;

fn send(message: RemoteMessage) -> Message {
    Message::Remote(message)
}

fn small<'a>(words: impl text::IntoFragment<'a>, color: crate::look::Shade) -> iced::widget::Text<'a> {
    text(words).size(SMALL_TEXT_SIZE).color(color)
}

/// The folder shown, which a click turns into a field to type another one.
fn path_line(remote: &RemotePanel) -> Element<'_, Message> {
    let root = remote.tree.root();
    let path: Element<'_, Message> = match &remote.path {
        Some(path) => text_input("/path/on/the/server", path)
            .id(path_input_id())
            .size(TEXT_SIZE)
            .padding(4)
            .style(style::input)
            .on_input(|path| send(RemoteMessage::PathChanged(path)))
            .on_submit(send(RemoteMessage::SubmitPath))
            .into(),
        None => {
            let words = root.map(|root| crate::sftp::plain(&root.to_string())).unwrap_or_default();
            let words = container(text(words).size(TEXT_SIZE).color(MUTED).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill);
            let field = button(words).padding([5, 5]).width(Length::Fill).style(style::plain).on_press_maybe(root.map(|_| send(RemoteMessage::EditPath)));
            container(field).id(tool_id(PATH)).into()
        }
    };
    let above = root.and_then(crate::sftp::RemotePath::parent).is_some();
    let up = container(icon_button(Icon::Up, above.then(|| send(RemoteMessage::Up)))).id(tool_id(UP));
    row![up, path].spacing(2).align_y(Alignment::Center).into()
}

fn upload_menu(remote: &RemotePanel) -> Element<'_, Message> {
    let line = |kind, label, message| {
        let line = row![icon(kind, SMALL, MUTED), text(label).size(TEXT_SIZE)].spacing(10).align_y(Alignment::Center);
        button(line).padding([6, 10]).width(Length::Fill).style(style::item(false)).on_press(send(message))
    };
    let to = remote.tree.target().map(|folder| crate::sftp::plain(&format!("To {folder}"))).unwrap_or_default();
    let to = container(small(to, FAINT).wrapping(text::Wrapping::WordOrGlyph)).padding([2, 10]);
    let menu = column![to, line(Icon::File, FILES, RemoteMessage::ChooseFiles), line(Icon::Folder, FOLDER, RemoteMessage::ChooseFolder)];
    container(menu.spacing(2)).width(MENU_WIDTH).padding(6).into()
}

/// What is chosen, and what can be done with it.
fn tools(remote: &RemotePanel, free: bool) -> Element<'_, Message> {
    let chosen = remote.tree.chosen();
    let words = match chosen {
        Some((path, size)) => {
            let name = crate::sftp::plain(&String::from_utf8_lossy(path.name()));
            size.map_or(name.clone(), |size| format!("{name}  {}", size_words(size)))
        }
        None => String::new(),
    };
    let download: Element<'_, Message> = match chosen {
        Some(_) => tool(Icon::Pull, DOWNLOAD, send(RemoteMessage::Download), false),
        None => icon_button(Icon::Pull, None),
    };
    let upload = tool(Icon::Push, UPLOAD, send(RemoteMessage::ToggleUpload), remote.upload_menu);
    let line = row![
        container(small(words, FAINT).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill),
        icon_button(Icon::Search, remote.viewer.searchable().then_some(Message::ToggleSearch)),
        download,
        popover(upload, (remote.upload_menu && free).then(|| upload_menu(remote))),
    ];
    container(line.align_y(Alignment::Center)).padding(iced::Padding { left: TEXT_INSET, right: 6.0, ..iced::Padding::ZERO }).into()
}

/// How far a transfer is, in words, and as a part of the whole when that is known.
fn progress(transfer: &Transfer) -> (String, Option<f32>) {
    let label = transfer.request.label();
    if transfer.stopping() {
        return (format!("Stopping: {label}"), None);
    }
    match &transfer.stage {
        Stage::Waiting | Stage::Looking => (format!("Looking at {label}…"), None),
        Stage::Asking(plan) => {
            let words = match (plan.existing(), plan.first_existing()) {
                (1, Some(name)) => format!("{name} is there already."),
                (existing, _) => format!("{existing} of {} files are there already.", plan.count()),
            };
            (words, None)
        }
        Stage::Copying { total, since } => {
            let done = transfer.progress.bytes.load(Ordering::Relaxed);
            let part = if *total == 0 { 1.0 } else { (done as f64 / *total as f64).min(1.0) };
            let mut words = format!("{label}  {:.0}% of {}", (part * 100.0).floor(), size_words(*total));
            let seconds = since.elapsed().as_secs_f64();
            // The first moment tells nothing about the speed.
            if seconds >= 1.0 {
                words.push_str(&format!(", {}/s", size_words((done as f64 / seconds) as u64)));
            }
            (words, Some(part as f32))
        }
    }
}

/// What is being copied, or how the last copying ended.
fn transfers(remote: &RemotePanel) -> Option<Element<'_, Message>> {
    let line = |start: Option<Element<'static, Message>>, words: String, color, close| {
        let words = container(small(words, color).wrapping(text::Wrapping::WordOrGlyph)).width(Length::Fill);
        row![].push(start).push(words).push(row_button(Icon::Close, MUTED, send(close))).spacing(8).align_y(Alignment::Center)
    };
    let body = match (remote.transfers.front(), &remote.outcome) {
        (Some(transfer), _) => {
            let (mut words, part) = progress(transfer);
            let asking = matches!(transfer.stage, Stage::Asking(_)).then(|| {
                let several = matches!(&transfer.stage, Stage::Asking(plan) if plan.count() > plan.existing());
                let skip = several.then(|| side(SKIP, send(RemoteMessage::Answer { replace: false })));
                row![side(REPLACE, send(RemoteMessage::Answer { replace: true }))].push(skip).spacing(6)
            });
            let more = remote.transfers.len() - 1;
            if more > 0 {
                words.push_str(&format!("  (+{more} waiting)"));
            }
            let arrow = icon(if transfer.request.uploads() { Icon::Push } else { Icon::Pull }, SMALL, ACCENT);
            let bar = part.map(|part| {
                let look = |_: &iced::Theme| progress_bar::Style { background: SURFACE.into(), bar: ACCENT.into(), border: iced::Border { radius: 2.0.into(), ..iced::Border::default() } };
                progress_bar(0.0..=1.0, part).girth(BAR).style(look)
            });
            column![line(Some(arrow), words, MUTED, RemoteMessage::Cancel)].push(asking).push(bar)
        }
        (None, Some(outcome)) => column![line(None, outcome.words.clone(), if outcome.failed { ERROR } else { MUTED }, RemoteMessage::Dismiss)],
        (None, None) => return None,
    };
    let body = container(body.spacing(6)).padding(iced::Padding { top: 7.0, bottom: 7.0, left: TEXT_INSET, right: 6.0 });
    Some(column![style::stripe(BORDER, LINE), body].into())
}

/// What could let the panel in: the agent first, and then a key for it.
fn agent(offer: &Offer, turning_on: bool) -> Element<'_, Message> {
    let names: Vec<String> = offer.keys.iter().map(|key| key_label(key)).collect();
    let (one, them) = if names.len() == 1 { ("has a passphrase", "it") } else { ("have a passphrase", "one of them") };
    let words = format!("{} {one}, which the panel cannot ask for. Give {them} to ssh-agent: you type the passphrase once, in a terminal.", names.join(", "));
    let (quiet, buttons) = if turning_on {
        ("Waiting for Windows…", column![])
    } else if offer.running {
        let add = |(key, name): (&std::path::PathBuf, &String)| Element::from(side(format!("Add {name}"), send(RemoteMessage::AddKey(key.clone()))));
        ("Windows keeps the key for your account, also after a restart, until you remove it with ssh-add -d.", column(offer.keys.iter().zip(&names).map(add)))
    } else {
        ("ssh-agent is part of Windows and is turned off. Windows may ask for an administrator to turn it on.", column![side(TURN_ON, send(RemoteMessage::TurnOnAgent))])
    };
    let words = text(words).size(TEXT_SIZE).color(MUTED).align_x(text::Alignment::Center);
    let quiet = small(quiet, FAINT).align_x(text::Alignment::Center);
    column![words, buttons.spacing(6).align_x(Alignment::Center), quiet].spacing(12).align_x(Alignment::Center).into()
}

/// The folders and the open file, or why there are none.
fn files<'a>(remote: &'a RemotePanel, font: Font, scale: f32, free: bool, held: &Held) -> Element<'a, Message> {
    if remote.link == Link::Down {
        let words = text("Disconnected.").size(TEXT_SIZE).color(MUTED);
        let quiet = small("Terminals stay connected.", FAINT);
        let connect = side(CONNECT, send(RemoteMessage::Reconnect));
        return iced::widget::center(column![words, connect, quiet].spacing(12).align_x(Alignment::Center)).padding(16).into();
    }
    if remote.link != Link::Up {
        let Some(problem) = &remote.problem else { return notice("Connecting…") };
        let words = text(problem.as_str()).size(TEXT_SIZE).color(MUTED).align_x(text::Alignment::Center);
        let again = side("Try again", send(RemoteMessage::Refresh));
        let help = remote.offer.as_ref().map(|offer| agent(offer, remote.turning_on));
        return iced::widget::center(column![words].push(help).push(again).spacing(12).align_x(Alignment::Center)).padding(16).into();
    }
    let problem = remote.problem.as_ref().map(|problem| container(small(problem.as_str(), ERROR)).padding([2, 12]));
    let tree = ListView::new(remote.tree.list(), |row| send(RemoteMessage::Click(row)));
    let body = column![container(path_line(remote)).padding([0, 6])].push(problem);
    body.push(container(Element::from(tree)).height(Length::FillPortion(2)))
        .push(style::stripe(BORDER, LINE))
        .push(tools(remote, free))
        .push(remote.viewer.search.as_ref().map(search_bar))
        .push(container(preview(&remote.viewer, font, scale, held)).height(Length::FillPortion(5)))
        .into()
}

pub fn remote_panel<'a>(remote: &'a RemotePanel, font: Font, scale: f32, free: bool, held: &Held) -> Element<'a, Message> {
    let title = container(small("Files on the server", MUTED).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill).padding([0, 8]);
    let mut header = row![title];
    if remote.link == Link::Up {
        header = header.push(tool(Icon::Refresh, "Refresh", send(RemoteMessage::Refresh), false)).push(tool(Icon::Plug, RECONNECT, send(RemoteMessage::Reconnect), false));
    }
    // It also ends a sign-in that takes long.
    if remote.link == Link::Up || remote.link == Link::Connecting {
        let hint = if remote.transfers.is_empty() { DISCONNECT } else { DISCONNECT_COPYING };
        header = header.push(tool(Icon::Unplug, hint, send(RemoteMessage::Disconnect), false));
    }
    let header = header.push(tool(Icon::Close, "Close  Ctrl+Shift+E", Message::ToggleFiles, false)).align_y(Alignment::Center);
    let body = container(files(remote, font, scale, free, held)).height(Length::Fill);
    column![container(header).padding([6, 6]), body].push(transfers(remote)).into()
}

//! The windows that add a workspace or an SSH bookmark.

use std::path::{Path, PathBuf};

use iced::widget::{Id, button, column, container, row, text};
use iced::{Alignment, Element, Length};

use super::forms::{key_label, ssh_folder};
use super::icons::{Icon, row_button};
use super::modal::{beside, choice, error, field, footer, hint, key_hint, main, modal, named, note, parts, quiet, side, title};
use super::sidebar::short_path;
use super::style::{self, FAINT, LINE, MUTED, PANEL, SMALL_TEXT_SIZE, TEXT_SIZE};
use super::{AddForm, Message, SshForm, Workspace};
use crate::sandbox::Isolation;
use crate::ssh_config::ConfigHost;

const WIDTH: f32 = 560.0;
/// The room for the suggested folders. It is always there, so nothing below moves as they change.
const FOLDERS_HEIGHT: f32 = 212.0;
/// The height of the list of keys before it scrolls.
const KEYS_HEIGHT: f32 = 120.0;
/// Together the lists leave the buttons in the smallest usual window.
const HOSTS_HEIGHT: f32 = 104.0;
const FOLDER_LIST_HEIGHT: f32 = 62.0;
pub const SAVE: &str = "Save";
pub const CONFIG_HOSTS: &str = "From ~/.ssh/config";

pub fn path_input_id() -> Id {
    Id::new("workspace-path")
}

pub fn ssh_user_id() -> Id {
    Id::new("ssh-user")
}

pub fn ssh_input_id() -> Id {
    Id::new("ssh-target")
}

/// A suggested folder by its own name: the folder it is in is what was typed.
fn suggestion(path: &str, selected: bool) -> Element<'_, Message> {
    let name = path.trim_end_matches(['/', '\\']);
    let name = &path[name.rfind(['/', '\\']).map_or(0, |at| at + 1)..];
    button(text(name).size(TEXT_SIZE).wrapping(text::Wrapping::None))
        .padding([4, 8])
        .width(Length::Fill)
        .style(style::item(selected))
        .on_press(Message::PickSuggestion(path.to_owned()))
        .into()
}

fn suggestions(form: &AddForm) -> Element<'_, Message> {
    let list: Element<'_, Message> = if form.suggestions.is_empty() {
        container(hint("The folders inside show here as you type.")).center(Length::Fill).into()
    } else {
        column(form.suggestions.iter().enumerate().map(|(index, path)| suggestion(path, index == form.selected))).into()
    };
    container(list).padding(4).width(Length::Fill).height(FOLDERS_HEIGHT).style(style::card(PANEL, LINE)).into()
}

pub fn workspace_dialog(form: &AddForm) -> Element<'_, Message> {
    let input = field("~/projects/name", &form.path).id(path_input_id()).on_input(Message::PathChanged).on_submit(Message::SubmitWorkspace);
    let folder = column![beside(input, [side("Browse…", Message::BrowseFolder)]), suggestions(form)].spacing(6);
    let mut body = column![title("New workspace", ""), named("Folder", folder)];
    // One level needs no choice.
    if Isolation::available().len() > 1 {
        let levels = Isolation::available().iter().map(|level| choice(level.label(), *level == form.isolation, Message::FormIsolation(*level)));
        let levels = row![style::segments(row(levels).spacing(2)), hint(form.isolation.summary())].spacing(12).align_y(Alignment::Center);
        body = body.push(named("Isolation level", levels));
    }
    let keys = || row![key_hint("Tab", "Complete"), key_hint("↑ ↓", "Choose")].spacing(16).into();
    let left = form.error.as_deref().map_or_else(keys, error);
    let buttons = row![quiet("Cancel", Message::Escape), main("Create", Message::SubmitWorkspace)];
    modal(parts(body, footer(left, buttons)), WIDTH)
}

/// The folders the keys come from: `~/.ssh`, which is always there, and those the user added.
fn key_folders<'a>(form: &'a SshForm, folders: &'a [PathBuf]) -> Element<'a, Message> {
    let line = |folder: &Path, removable: bool| -> Element<'a, Message> {
        let name = container(text(short_path(folder)).size(TEXT_SIZE).color(MUTED).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill);
        let remove = removable.then(|| row_button(Icon::Minus, FAINT, Message::RemoveSshFolder(folder.to_path_buf())));
        row![name].push(remove).align_y(Alignment::Center).into()
    };
    let standard = ssh_folder().map(|folder| line(&folder, false));
    let list = column(standard).extend(folders.iter().map(|folder| line(folder, true))).spacing(2);
    let input = field("another folder with keys", &form.folder).on_input(Message::SshFolderChanged).on_submit(Message::AddSshFolder);
    let input = beside(input, [side("Browse…", Message::BrowseSshFolder), side("Add", Message::AddSshFolder)]);
    column![container(style::scroll(list)).max_height(FOLDER_LIST_HEIGHT), input].push(form.folder_error.as_deref().map(error)).spacing(6).into()
}

/// A host of the user's own settings, which a click puts into the address.
fn config_host(host: &ConfigHost, chosen: bool) -> Element<'_, Message> {
    let detail = host.detail().map(|detail| text(detail).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None));
    let line = row![text(host.alias.as_str()).size(TEXT_SIZE).wrapping(text::Wrapping::None)].push(detail).spacing(10).align_y(Alignment::Center);
    let line = container(line).clip(true).width(Length::Fill);
    button(line).padding([4, 8]).width(Length::Fill).style(style::item(chosen)).on_press(Message::SshTargetChanged(host.alias.clone())).into()
}

/// The form of a new bookmark, or of `edited`, which has one already.
pub fn ssh_dialog<'a>(form: &'a SshForm, folders: &'a [PathBuf], edited: Option<&'a Workspace>) -> Element<'a, Message> {
    let address = |hint| field(hint, &form.target).id(ssh_input_id()).on_input(Message::SshTargetChanged).on_submit(Message::SubmitSsh);
    let mut body = match edited {
        Some(workspace) => {
            let user = field("as ssh decides", &form.user).id(ssh_user_id()).on_input(Message::SshUserChanged).on_submit(Message::SubmitSsh);
            let fields = row![container(named("Address", address("host:port"))).width(Length::FillPortion(3)), container(named("User", user)).width(Length::FillPortion(2))];
            column![title("Edit SSH connection", &workspace.record.name), fields.spacing(10)]
        }
        None => column![title("New SSH bookmark", ""), named("Address", address("user@host:port"))],
    };
    if !form.hosts.is_empty() {
        let hosts = column(form.hosts.iter().map(|host| config_host(host, form.target.trim() == host.alias)));
        body = body.push(named(CONFIG_HOSTS, container(style::scroll(hosts)).max_height(HOSTS_HEIGHT)));
    }
    // A key with a name of its own is not tried unless chosen here.
    if !form.keys.is_empty() {
        let any = std::iter::once(choice("Any key", form.key.is_none(), Message::SshKey(None)));
        let keys = form.keys.iter().map(|key| choice(key_label(key), form.key.as_ref() == Some(key), Message::SshKey(Some(key.clone()))));
        let keys = container(style::scroll(row(any.chain(keys)).spacing(2).wrap())).max_height(KEYS_HEIGHT);
        body = body.push(named("Sign in with", style::segments(keys)));
    }
    body = body.push(named("Key folders", key_folders(form, folders)));
    let copying = edited.and_then(|workspace| workspace.remote.as_ref()).is_some_and(|remote| !remote.transfers.is_empty());
    let connected = edited.and_then(|workspace| workspace.tabs.as_ref()).is_some_and(|tabs| tabs.iter().any(|tab| tab.failed.is_none()));
    let hint = match (copying, connected) {
        (true, _) => "Saving ends the copying of files.",
        (false, true) => "Open terminals stay connected as they are.",
        (false, false) => "Passwords are never saved.",
    };
    let buttons = row![quiet("Cancel", Message::Escape), main(if edited.is_some() { SAVE } else { "Connect" }, Message::SubmitSsh)];
    modal(parts(body, footer(note(form.error.as_deref(), hint), buttons)), WIDTH)
}

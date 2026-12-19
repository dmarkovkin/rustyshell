//! The windows for committing and for a sandbox's SSH keys.

use std::collections::HashSet;

use iced::widget::{Id, button, checkbox, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Length};

use super::icons::{Icon, labeled_button, row_button};
use super::modal::modal;
use super::style::{self, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE};
use super::{Message, Workspace};
use crate::changes::{Change, ChangeSet};
use crate::git::Branch;
use crate::keys::KeyInfo;
use crate::sandbox::Isolation;

const COMMIT_WIDTH: f32 = 560.0;
const KEYS_WIDTH: f32 = 660.0;
const PUBLIC_KEY_PREVIEW: usize = 54;
/// The height of the commit window's file list before it scrolls.
const FILES_HEIGHT: f32 = 220.0;
const BRANCHES_WIDTH: f32 = 420.0;
/// The height of the branch list before it scrolls.
const BRANCHES_HEIGHT: f32 = 360.0;

pub fn new_branch_input_id() -> Id {
    Id::new("new-branch")
}

pub fn commit_input_id() -> Id {
    Id::new("commit-message")
}

pub struct CommitDialog {
    pub workspace: u64,
    pub name: String,
    pub email: String,
    /// Whether the user changed the name or the email, which the settings read later then leave.
    pub author_edited: (bool, bool),
    pub message: String,
    /// The folder's changes, once read.
    pub changes: Option<Result<ChangeSet, String>>,
    /// The paths left out of the commit.
    pub excluded: HashSet<String>,
    pub error: Option<String>,
}

impl CommitDialog {
    fn shown(&self) -> &[Change] {
        match &self.changes {
            Some(Ok(set)) => &set.changes,
            _ => &[],
        }
    }

    /// Leaves out every listed file, or takes all of them back when some are left out.
    pub fn toggle_all(&mut self) {
        if self.excluded.is_empty() {
            self.excluded = self.shown().iter().map(|change| change.path.clone()).collect();
        } else {
            self.excluded.clear();
        }
    }

    /// The paths git must leave out: each excluded file, and a moved one's source with it.
    pub fn excluded_paths(&self) -> Vec<String> {
        self.shown()
            .iter()
            .filter(|change| self.excluded.contains(&change.path))
            .flat_map(|change| change.from.iter().chain([&change.path]).cloned())
            .collect()
    }
}

pub struct BranchDialog {
    pub workspace: u64,
    /// The branches, once read.
    pub branches: Option<Result<Vec<Branch>, String>>,
    /// The name of a branch to create at the current commit.
    pub new_name: String,
    pub error: Option<String>,
}

pub struct KeysDialog {
    pub workspace: u64,
    pub keys: Vec<KeyInfo>,
    pub error: Option<String>,
}

fn title<'a>(label: &'a str, workspace: &'a Workspace) -> Element<'a, Message> {
    let close = row_button(Icon::Close, MUTED, Message::Escape);
    row![
        text(label).size(TEXT_SIZE).color(TEXT),
        container(text(workspace.record.name.as_str()).size(TEXT_SIZE).color(FAINT)).width(Length::Fill),
        close,
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

pub fn commit_dialog<'a>(workspace: &'a Workspace, dialog: &'a CommitDialog) -> Element<'a, Message> {
    let input = text_input("commit message", &dialog.message)
        .id(commit_input_id())
        .size(TEXT_SIZE)
        .padding(6)
        .style(style::input)
        .on_input(Message::CommitMessageChanged)
        .on_submit(Message::SubmitCommit);
    let hint = "Runs in a new tab of this workspace, so hooks run at its isolation level.";
    let author = |placeholder, value: &'a str, message: fn(String) -> Message| {
        text_input(placeholder, value).size(TEXT_SIZE).padding(6).style(style::input).on_input(message)
    };
    let authors = row![
        author("author name", &dialog.name, Message::CommitNameChanged),
        author("author email", &dialog.email, Message::CommitEmailChanged),
    ]
    .spacing(6);
    let mut items = column![title("Commit", workspace), authors, input, files(dialog)].spacing(10);
    if let Some(error) = &dialog.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    let actions = row![
        container(text(hint).size(SMALL_TEXT_SIZE).color(FAINT)).width(Length::Fill),
        labeled_button(Icon::Commit, "commit", Some(Message::SubmitCommit)),
    ]
    .align_y(Alignment::Center);
    modal(items.push(actions).into(), COMMIT_WIDTH)
}

fn file_row(change: &Change, included: bool) -> Element<'_, Message> {
    let color = change.color();
    let path = match &change.from {
        Some(from) => format!("{from} → {}", change.path),
        None => change.path.clone(),
    };
    let toggle = Message::CommitToggleFile(change.path.clone());
    row![
        checkbox(included).on_toggle(move |_| toggle.clone()),
        text(change.letter().to_string()).size(SMALL_TEXT_SIZE).color(Color::from_rgb8(color.r, color.g, color.b)),
        container(text(path).size(SMALL_TEXT_SIZE).color(if included { TEXT } else { FAINT }).wrapping(text::Wrapping::None))
            .clip(true)
            .width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// The files the commit takes, each with a box to leave it out.
fn files(dialog: &CommitDialog) -> Element<'_, Message> {
    let set = match &dialog.changes {
        None => return text("Reading the changes…").size(SMALL_TEXT_SIZE).color(FAINT).into(),
        Some(Err(error)) => return text(error.as_str()).size(SMALL_TEXT_SIZE).color(FAINT).into(),
        Some(Ok(set)) if set.total == 0 => return text("No changes.").size(SMALL_TEXT_SIZE).color(FAINT).into(),
        Some(Ok(set)) => set,
    };
    let chosen = set.total - dialog.excluded.len();
    let all = checkbox(dialog.excluded.is_empty())
        .label(format!("{chosen} of {} files", set.total))
        .text_size(SMALL_TEXT_SIZE)
        .on_toggle(|_| Message::CommitToggleAll);
    let list = column(set.changes.iter().map(|change| file_row(change, !dialog.excluded.contains(&change.path)))).spacing(3);
    let mut items = column![all, container(scrollable(list)).max_height(FILES_HEIGHT)].spacing(6);
    if set.total > set.changes.len() {
        let rest = format!("and {} more, committed too", set.total - set.changes.len());
        items = items.push(text(rest).size(SMALL_TEXT_SIZE).color(FAINT));
    }
    items.into()
}

fn branch_row<'a>(branch: &'a Branch, current: bool) -> Element<'a, Message> {
    let color = if current { style::BRANCH } else if branch.remote { MUTED } else { TEXT };
    let mut line = row![container(text(branch.name.as_str()).size(TEXT_SIZE).color(color).wrapping(text::Wrapping::None)).clip(true).width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    if current {
        line = line.push(text("current").size(SMALL_TEXT_SIZE).color(FAINT));
    }
    let row = button(line).padding([4, 8]).width(Length::Fill).style(style::item(current));
    if current { row.into() } else { row.on_press(Message::SwitchBranch(branch.clone())).into() }
}

/// The branches to switch to: local ones, then remote ones that have no local branch yet.
pub fn branch_dialog<'a>(workspace: &'a Workspace, dialog: &'a BranchDialog) -> Element<'a, Message> {
    let current = workspace.git.as_ref().map(|status| status.branch.as_str());
    let list: Element<'_, Message> = match &dialog.branches {
        None => text("Reading the branches…").size(SMALL_TEXT_SIZE).color(FAINT).into(),
        Some(Err(error)) => text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR).into(),
        Some(Ok(branches)) if branches.is_empty() => text("No branches yet.").size(SMALL_TEXT_SIZE).color(FAINT).into(),
        Some(Ok(branches)) => {
            let rows = branches.iter().map(|branch| branch_row(branch, !branch.remote && current == Some(branch.name.as_str())));
            container(scrollable(column(rows).spacing(2))).max_height(BRANCHES_HEIGHT).into()
        }
    };
    let input = text_input("new branch", &dialog.new_name)
        .id(new_branch_input_id())
        .size(TEXT_SIZE)
        .padding(6)
        .style(style::input)
        .on_input(Message::NewBranchChanged)
        .on_submit(Message::CreateBranch);
    let create = row![input, labeled_button(Icon::Plus, "create", Some(Message::CreateBranch))].spacing(6).align_y(Alignment::Center);
    let mut items = column![title("Branches", workspace), create].spacing(10);
    if let Some(error) = &dialog.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    let hint = "Creates at the current commit, or switches, in a new tab of this workspace. A remote branch becomes a local one.";
    let items = items.push(list).push(text(hint).size(SMALL_TEXT_SIZE).color(FAINT));
    modal(items.into(), BRANCHES_WIDTH)
}

fn key_row(key: &KeyInfo) -> Element<'_, Message> {
    let public = key.public.as_deref().unwrap_or("no public key");
    let preview: String = public.chars().take(PUBLIC_KEY_PREVIEW).collect();
    let mut line = row![
        text(key.name.as_str()).size(TEXT_SIZE).color(TEXT),
        container(text(preview).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::None))
            .clip(true)
            .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if let Some(public) = &key.public {
        line = line.push(
            button(text("copy").size(SMALL_TEXT_SIZE))
                .padding([3, 8])
                .style(style::plain)
                .on_press(Message::CopyText(public.clone())),
        );
    }
    line.into()
}

pub fn keys_dialog<'a>(workspace: &'a Workspace, dialog: &'a KeysDialog) -> Element<'a, Message> {
    let explanation = match workspace.record.isolation {
        Isolation::Full => "This workspace uses your own ~/.ssh.",
        Isolation::Sandbox => "Keys for git and ssh in sandboxes. All sandbox workspaces share them.",
        Isolation::Offline => "Keys for this offline workspace. Without network they serve local tools only.",
    };
    let mut items = column![title("SSH keys", workspace), text(explanation).size(SMALL_TEXT_SIZE).color(MUTED)].spacing(10);
    if workspace.record.isolation != Isolation::Full {
        let list: Element<'_, Message> = if dialog.keys.is_empty() {
            text("No keys yet.").size(SMALL_TEXT_SIZE).color(FAINT).into()
        } else {
            scrollable(column(dialog.keys.iter().map(key_row)).spacing(4)).into()
        };
        items = items.push(list).push(
            row![
                labeled_button(Icon::Key, "new key", Some(Message::GenerateKey)),
                labeled_button(Icon::Key, "import key file", Some(Message::BrowseKey)),
            ]
            .spacing(6),
        );
        let advice = "A key read by a sandbox is readable by every program there. Prefer a read-only \
                      deploy key: pulling works, and a stolen key cannot push.";
        items = items.push(text(advice).size(SMALL_TEXT_SIZE).color(FAINT));
    }
    if let Some(error) = &dialog.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    modal(items.into(), KEYS_WIDTH)
}

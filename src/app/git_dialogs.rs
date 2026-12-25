//! The windows for committing and for a sandbox's SSH keys.

use std::collections::HashSet;

use iced::widget::{Id, button, checkbox, column, container, row, text};
use iced::{Alignment, Element, Length};

use super::icons::Icon;
use super::modal::{beside, error, field, footer, hint, main, modal, named, note, parts, quiet, side, side_with_icon, title};
use super::style::{self, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE};
use super::{Message, Workspace};
use crate::changes::{Change, ChangeSet};
use crate::git::Branch;
use crate::keys::KeyInfo;
use crate::sandbox::Isolation;

const COMMIT_WIDTH: f32 = 560.0;
const KEYS_WIDTH: f32 = 660.0;
const PUBLIC_KEY_PREVIEW: usize = 54;
const CHECKBOX_SIZE: f32 = 14.0;
/// The height of the commit window's file list before it scrolls.
const FILES_HEIGHT: f32 = 220.0;
/// The height of the key list before it scrolls.
const KEYS_HEIGHT: f32 = 240.0;
const PUSH_WIDTH: f32 = 460.0;
const BRANCHES_WIDTH: f32 = 460.0;
/// The height of the branch list before it scrolls.
const BRANCHES_HEIGHT: f32 = 360.0;

pub fn new_branch_input_id() -> Id {
    Id::new("new-branch")
}

pub fn commit_input_id() -> Id {
    Id::new("commit-message")
}

/// Asks before a push: what goes where, and what may stand in its way.
pub fn push_question(workspace: &Workspace) -> Element<'_, Message> {
    let line = |words: String| text(words).size(TEXT_SIZE).color(MUTED);
    let status = workspace.git.as_ref();
    let (branch, upstream) = status.map_or(("the branch", None), |status| (status.branch.as_str(), status.upstream.as_deref()));
    let ahead = status.map_or(0, |status| status.ahead);
    let what = match (upstream, ahead) {
        (Some(upstream), 0) => format!("There is nothing new for {upstream}."),
        (Some(upstream), 1) => format!("1 commit goes to {upstream}."),
        (Some(upstream), ahead) => format!("{ahead} commits go to {upstream}."),
        (None, _) => "The remote has no such branch yet. It will be made there.".to_owned(),
    };
    let left = status.map(|status| status.changed).filter(|changed| *changed > 0).map(|changed| match changed {
        1 => line("1 changed file is not committed and stays here.".to_owned()),
        changed => line(format!("{changed} changed files are not committed and stay here.")),
    });
    let behind = status.filter(|status| status.behind > 0).map(|status| {
        let commits = if status.behind == 1 { "1 commit".to_owned() } else { format!("{} commits", status.behind) };
        text(format!("The remote has {commits} you do not have: pull first, or git refuses.")).size(TEXT_SIZE).color(style::YELLOW)
    });
    let state = column![line(what)].push(left).push(behind).spacing(4);
    let buttons = row![quiet("Cancel", Message::Escape), main("Push", Message::ConfirmPush)];
    modal(parts(column![title(format!("Push {branch}?"), &workspace.record.name), state], footer(hint("Enter pushes, Escape cancels."), buttons)), PUSH_WIDTH)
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

pub fn commit_dialog<'a>(workspace: &'a Workspace, dialog: &'a CommitDialog) -> Element<'a, Message> {
    let author = |name, value: &str, message: fn(String) -> Message| named(name, field("", value).on_input(message));
    let authors = row![author("Author", &dialog.name, Message::CommitNameChanged), author("Email", &dialog.email, Message::CommitEmailChanged)].spacing(12);
    let message = field("what changes and why", &dialog.message).id(commit_input_id()).on_input(Message::CommitMessageChanged).on_submit(Message::SubmitCommit);
    let body = column![title("Commit", &workspace.record.name), authors, named("Message", message), files(dialog)];
    let hint = "Runs in a new tab of this workspace, so hooks run at its isolation level.";
    let buttons = row![quiet("Cancel", Message::Escape), main("Commit", Message::SubmitCommit)];
    modal(parts(body, footer(note(dialog.error.as_deref(), hint), buttons)), COMMIT_WIDTH)
}

fn file_row(change: &Change, included: bool) -> Element<'_, Message> {
    let color = change.color();
    let path = match &change.from {
        Some(from) => format!("{from} → {}", change.path),
        None => change.path.clone(),
    };
    let toggle = Message::CommitToggleFile(change.path.clone());
    row![
        checkbox(included).size(CHECKBOX_SIZE).on_toggle(move |_| toggle.clone()),
        text(change.letter().to_string()).size(SMALL_TEXT_SIZE).color(color),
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
        None => return hint("Reading the changes…"),
        Some(Err(reason)) => return error(reason.as_str()),
        Some(Ok(set)) if set.total == 0 => return hint("No changes."),
        Some(Ok(set)) => set,
    };
    let chosen = set.total - dialog.excluded.len();
    let all = checkbox(dialog.excluded.is_empty())
        .size(CHECKBOX_SIZE)
        .label(format!("{chosen} of {} files", set.total))
        .text_size(SMALL_TEXT_SIZE)
        .on_toggle(|_| Message::CommitToggleAll);
    let list = column(set.changes.iter().map(|change| file_row(change, !dialog.excluded.contains(&change.path)))).spacing(3);
    let mut items = column![all, container(style::scroll(list)).max_height(FILES_HEIGHT)].spacing(6);
    if set.total > set.changes.len() {
        let rest = format!("and {} more, committed too", set.total - set.changes.len());
        items = items.push(hint(rest));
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
        None => hint("Reading the branches…"),
        Some(Err(reason)) => error(reason.as_str()),
        Some(Ok(branches)) if branches.is_empty() => hint("No branches yet."),
        Some(Ok(branches)) => {
            let rows = branches.iter().map(|branch| branch_row(branch, !branch.remote && current == Some(branch.name.as_str())));
            container(style::scroll(column(rows).spacing(2))).max_height(BRANCHES_HEIGHT).into()
        }
    };
    let input = field("new branch", &dialog.new_name).id(new_branch_input_id()).on_input(Message::NewBranchChanged).on_submit(Message::CreateBranch);
    let hint = "Creates at the current commit, or switches, in a new tab of this workspace. A remote branch becomes a local one.";
    let body = column![title("Branches", &workspace.record.name), beside(input, [side("Create", Message::CreateBranch)]), list];
    modal(parts(body, footer(note(dialog.error.as_deref(), hint), row![])), BRANCHES_WIDTH)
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
            button(text("Copy").size(SMALL_TEXT_SIZE))
                .padding([4, 10])
                .style(style::raised)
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
    let mut body = column![title("SSH keys", &workspace.record.name), text(explanation).size(TEXT_SIZE).color(MUTED)];
    let mut advice = "";
    if workspace.record.isolation != Isolation::Full {
        let list: Element<'_, Message> = if dialog.keys.is_empty() {
            hint("No keys yet.")
        } else {
            container(style::scroll(column(dialog.keys.iter().map(key_row)).spacing(4))).max_height(KEYS_HEIGHT).into()
        };
        let add = row![
            side_with_icon(Icon::Key, "New key", Message::GenerateKey),
            side_with_icon(Icon::Folder, "Import a key file…", Message::BrowseKey),
        ];
        body = body.push(list).push(add.spacing(6));
        advice = "A key read by a sandbox is readable by every program there. Prefer a read-only \
                  deploy key: pulling works, and a stolen key cannot push.";
    }
    modal(parts(body, footer(note(dialog.error.as_deref(), advice), row![])), KEYS_WIDTH)
}

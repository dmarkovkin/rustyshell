//! The modal window that edits a workspace's environment variables.

use iced::widget::{Id, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length};

use super::forms::EnvInput;
use super::modal::modal;
use super::icons::{Icon, row_button};
use super::style::{self, ERROR, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT, TEXT_SIZE};
use super::{Message, Workspace};
use std::path::{Path, PathBuf};

use crate::environment::{Variable, host_variable, same_name};
use crate::sandbox::Isolation;

const WIDTH: f32 = 620.0;

pub fn env_input_id() -> Id {
    Id::new("workspace-env")
}

/// Names a sandbox sets itself, which a variable can read there whatever the application has.
const MADE_INSIDE: [&str; 4] = ["HOME", "PATH", "TERM", "COLORTERM"];

/// Whether a variable reads a name set nowhere: not by the application, by a sandbox, or by a
/// variable before it. Such a variable is left out of terminals.
fn unset(variables: &[Variable], index: usize) -> bool {
    let set = |name: &String| {
        host_variable(name).is_some()
            || MADE_INSIDE.iter().any(|made| same_name(made, name))
            || variables[..index].iter().any(|earlier| same_name(&earlier.name, name))
    };
    !variables[index].references().iter().all(set)
}

/// The folders a variable names in full that its workspace's sandbox does not show.
pub fn hidden_folders(workspace: &Workspace, variable: &Variable, read_only: &[PathBuf]) -> Vec<String> {
    let record = &workspace.record;
    if record.isolation == Isolation::Full || record.ssh.is_some() {
        return Vec::new();
    }
    let separator = if cfg!(windows) { ';' } else { ':' };
    // A path, not a URL such as `http://host` split at its colon.
    let path = |entry: &String| Path::new(entry).is_absolute() && !entry.starts_with("//");
    variable
        .written_entries(separator)
        .into_iter()
        .filter(|entry| path(entry) && !crate::sandbox::shows(Path::new(entry), &record.directory, &record.access.writable, read_only))
        .collect()
}

fn variable_row<'a>(workspace: &'a Workspace, index: usize, read_only: &[PathBuf]) -> Element<'a, Message> {
    let variable = &workspace.record.env[index];
    let unset = unset(&workspace.record.env, index);
    let label = text(variable.to_string()).size(TEXT_SIZE).wrapping(text::Wrapping::WordOrGlyph);
    let label = if unset { label.color(ERROR) } else { label.color(MUTED) };
    let hidden = hidden_folders(workspace, variable, read_only);
    let mut description = column![label].spacing(2);
    if !hidden.is_empty() {
        let note = format!("Not seen in the sandbox: {}. Share it in Settings under Read-only in sandboxes.", hidden.join(", "));
        description = description.push(text(note).size(SMALL_TEXT_SIZE).color(FAINT).wrapping(text::Wrapping::WordOrGlyph));
    }
    let mut line = row![container(description).width(Length::Fill)].spacing(8).align_y(Alignment::Center);
    if unset {
        line = line.push(text("not set").size(SMALL_TEXT_SIZE).color(ERROR));
    }
    let remove = Message::RemoveVariable { workspace: workspace.record.id, name: variable.name.clone() };
    let remove = row_button(Icon::Minus, FAINT, remove);
    line.push(remove).into()
}

fn dialog<'a>(workspace: &'a Workspace, input: &'a EnvInput, read_only: &[PathBuf]) -> Element<'a, Message> {
    let close = row_button(Icon::Close, MUTED, Message::Escape);
    let title = row![
        text("Environment").size(TEXT_SIZE).color(TEXT),
        container(text(workspace.record.name.as_str()).size(TEXT_SIZE).color(FAINT)).width(Length::Fill),
        close,
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let variables = column((0..workspace.record.env.len()).map(|index| variable_row(workspace, index, read_only))).spacing(2);
    let field = text_input("NAME=value, NAME=$VAR or PATH=$PATH:/more", &input.text)
        .id(env_input_id())
        .size(TEXT_SIZE)
        .padding(6)
        .style(style::input)
        .on_input(Message::EnvInputChanged)
        .on_submit(Message::AddVariable);
    let add = button(text("add").size(TEXT_SIZE)).padding([6, 12]).style(style::plain).on_press(Message::AddVariable);
    let hint = "$VAR takes the value when a terminal starts and saves only the name; in a sandbox it \
                reads what the sandbox sets, so PATH=$PATH:/more extends its PATH. $$ is a dollar. \
                Running terminals keep what they have.";

    let mut items = column![
        title,
        scrollable(variables).height(Length::Shrink),
        row![field, add].spacing(4).align_y(Alignment::Center),
    ]
    .spacing(10);
    if let Some(error) = &input.error {
        items = items.push(text(error.as_str()).size(SMALL_TEXT_SIZE).color(ERROR));
    }
    items.push(text(hint).size(SMALL_TEXT_SIZE).color(FAINT)).into()
}

pub fn env_dialog<'a>(workspace: &'a Workspace, input: &'a EnvInput, read_only: &[PathBuf]) -> Element<'a, Message> {
    modal(dialog(workspace, input, read_only), WIDTH)
}

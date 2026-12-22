//! The search window: finds a saved command, an open terminal or something to do, and keeps the
//! library of commands.

use iced::Task;
use iced::widget::{Id, operation};

use super::actions::Action;
use super::reveal::reveal;
use super::style::Status;
use super::tile_view::Tile;
use super::{App, Message};
use crate::library::{SavedCommand, filter, store};
use super::sidebar::short_path;
use crate::ssh::SshBookmark;
use crate::terminal::TerminalId;
use crate::terminal::input::encode_paste;

/// The space a group's heading takes, which shows again above the group's first line.
pub const HEADING_HEIGHT: f32 = 30.0;

pub fn query_input_id() -> Id {
    Id::new("command-query")
}

pub fn alias_input_id() -> Id {
    Id::new("command-alias")
}

pub fn list_id() -> Id {
    Id::new("command-list")
}

/// Names a line of the list by its position there.
pub fn line_id(position: usize) -> Id {
    Id::from(format!("command-line:{position}"))
}

/// A command being written, or changed when it has a former alias.
#[derive(Default)]
pub struct Editor {
    pub alias: String,
    pub command: String,
    pub former: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Palette {
    pub query: String,
    /// The position in the list of what was found.
    pub selected: usize,
    /// Stands in place of the list while a command is written.
    pub editor: Option<Editor>,
    /// The alias whose removal waits for a second click.
    pub confirming: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// A saved command, by its place in the library.
    Command(usize),
    Terminal(TerminalId),
    /// A workspace or a bookmark without a terminal, which opens its first one.
    Workspace(u64),
    Action(Action),
}

impl Entry {
    /// The group it is listed in.
    pub fn group(self) -> &'static str {
        match self {
            Self::Command(_) => "Commands",
            Self::Terminal(_) | Self::Workspace(_) => "Terminals",
            Self::Action(_) => "Actions",
        }
    }
}

/// One line of the list.
pub struct Found {
    pub entry: Entry,
    pub title: String,
    pub detail: String,
    /// The tile of the workspace it is or belongs to.
    pub tile: Option<Tile>,
    /// The state of a terminal, for its mark.
    pub status: Option<Status>,
}

#[derive(Debug, Clone)]
pub enum CommandMessage {
    Open,
    Query(String),
    Step(isize),
    /// Enter: takes the selected line, or saves the command being written. With `run`, a command
    /// is not only pasted but also run.
    Submit { run: bool },
    /// Takes a line that was clicked.
    Pick(Entry),
    New,
    Edit(usize),
    Alias(String),
    Command(String),
    Save,
    /// Back from writing a command to the list.
    Back,
    Remove(String),
}

/// Whether what the user typed is in one of the texts.
fn matches(query: &str, texts: [&str; 2]) -> bool {
    texts.iter().any(|text| text.to_lowercase().contains(query))
}

impl App {
    /// What the search window lists: commands, terminals, then actions.
    pub(super) fn found(&self) -> Vec<Found> {
        let Some(palette) = &self.palette else { return Vec::new() };
        let query = palette.query.trim().to_lowercase();
        let commands = filter(&self.commands, &query).into_iter().map(|index| {
            let SavedCommand { alias, command } = &self.commands[index];
            Found { entry: Entry::Command(index), title: alias.clone(), detail: command.lines().next().unwrap_or_default().to_owned(), tile: None, status: None }
        });
        let shown = self.active_terminal().map(crate::terminal::Terminal::id);
        let mut terminals = Vec::new();
        for workspace in &self.workspaces {
            let record = &workspace.record;
            if let Some(tabs) = &workspace.tabs {
                // The terminal in view needs no finding.
                terminals.extend(tabs.iter().filter(|tab| Some(tab.id) != shown).map(|tab| Found {
                    entry: Entry::Terminal(tab.id),
                    title: tab.label().to_owned(),
                    detail: record.name.clone(),
                    tile: Some(Tile::of(record)),
                    status: Some(tab.status()),
                }));
            } else {
                let detail = record.ssh.as_ref().map_or_else(|| short_path(&record.directory), |bookmark| format!("SSH, {}", SshBookmark::label(bookmark)));
                terminals.push(Found { entry: Entry::Workspace(record.id), title: record.name.clone(), detail, tile: Some(Tile::of(record)), status: None });
            }
        }
        let place = self.active_workspace().map_or("", |workspace| workspace.record.name.as_str());
        let actions = self.actions().map(|action| Found {
            entry: Entry::Action(action),
            title: action.label().to_owned(),
            detail: if action.in_workspace() { format!("in {place}") } else { String::new() },
            tile: None,
            status: None,
        });
        // An action is found by its name alone, or a workspace's name would bring all of them.
        let actions = actions.filter(|found| matches(&query, [&found.title, ""]));
        let terminals = terminals.into_iter().filter(|found| matches(&query, [&found.title, &found.detail]));
        commands.chain(terminals).chain(actions).collect()
    }

    pub(super) fn command_message(&mut self, message: CommandMessage) -> Task<Message> {
        if let CommandMessage::Open = message {
            self.close_forms();
            self.palette = Some(Palette::default());
            return operation::focus(query_input_id());
        }
        let Some(palette) = &mut self.palette else { return Task::none() };
        match message {
            CommandMessage::Open => {}
            CommandMessage::Query(query) => {
                palette.query = query;
                palette.selected = 0;
                palette.confirming = None;
                return reveal(list_id(), line_id(0), HEADING_HEIGHT);
            }
            CommandMessage::Step(step) => {
                let count = if palette.editor.is_some() { 0 } else { self.found().len() };
                if let Some(palette) = self.palette.as_mut().filter(|_| count > 0) {
                    palette.selected = palette.selected.saturating_add_signed(step).min(count - 1);
                    return reveal(list_id(), line_id(palette.selected), HEADING_HEIGHT);
                }
            }
            CommandMessage::Submit { .. } if palette.editor.is_some() => return self.command_message(CommandMessage::Save),
            CommandMessage::Submit { run } => {
                let selected = palette.selected;
                if let Some(found) = self.found().get(selected) {
                    return self.take(found.entry, run);
                }
            }
            CommandMessage::Pick(entry) => return self.take(entry, false),
            CommandMessage::New => {
                palette.editor = Some(Editor::default());
                return operation::focus(alias_input_id());
            }
            CommandMessage::Edit(index) => {
                if let Some(SavedCommand { alias, command }) = self.commands.get(index).cloned() {
                    palette.editor = Some(Editor { former: Some(alias.clone()), alias, command, error: None });
                    return operation::focus(alias_input_id());
                }
            }
            CommandMessage::Alias(alias) => {
                if let Some(editor) = &mut palette.editor {
                    editor.alias = alias;
                    editor.error = None;
                }
            }
            CommandMessage::Command(command) => {
                if let Some(editor) = &mut palette.editor {
                    editor.command = command;
                    editor.error = None;
                }
            }
            CommandMessage::Save => {
                let Some(editor) = &mut palette.editor else { return Task::none() };
                match SavedCommand::new(&editor.alias, &editor.command) {
                    Ok(command) => {
                        store(&mut self.commands, editor.former.as_deref(), command);
                        palette.editor = None;
                        self.save();
                        return operation::focus(query_input_id());
                    }
                    Err(error) => editor.error = Some(error),
                }
            }
            CommandMessage::Back => {
                palette.editor = None;
                return operation::focus(query_input_id());
            }
            CommandMessage::Remove(alias) => {
                if palette.confirming.as_deref() != Some(alias.as_str()) {
                    palette.confirming = Some(alias);
                    return Task::none();
                }
                palette.confirming = None;
                self.commands.retain(|item| item.alias != alias);
                palette.selected = 0;
                self.save();
            }
        }
        Task::none()
    }

    /// Does what a line of the list stands for.
    fn take(&mut self, entry: Entry, run: bool) -> Task<Message> {
        match entry {
            Entry::Command(index) => {
                self.paste_command(index, run);
                Task::none()
            }
            Entry::Terminal(id) => self.update(Message::FocusTab(id)),
            Entry::Workspace(id) => {
                self.close_forms();
                self.update(Message::SelectWorkspace(id))
            }
            Entry::Action(action) => self.run_action(action),
        }
    }

    /// Pastes into the shown terminal, as the clipboard would, and hands it the keyboard.
    fn paste_command(&mut self, index: usize, run: bool) {
        let (Some(item), Some(terminal)) = (self.commands.get(index), self.active_terminal()) else { return };
        let mut bytes = encode_paste(&item.command, terminal.mode());
        if run {
            bytes.push(b'\r');
        }
        if let Some(tabs) = self.active_tabs_mut() {
            tabs.active_mut().input(bytes);
        }
        self.palette = None;
    }
}

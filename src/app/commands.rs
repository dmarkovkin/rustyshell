//! The command library window: find a saved command by alias and paste it into the terminal.

use iced::Task;
use iced::widget::{Id, operation};

use super::{App, Message};
use crate::library::{SavedCommand, filter, upsert};
use crate::terminal::input::encode_paste;

pub fn query_input_id() -> Id {
    Id::new("command-query")
}

pub fn alias_input_id() -> Id {
    Id::new("command-alias")
}

#[derive(Default)]
pub struct Palette {
    pub query: String,
    /// The position in the filtered list.
    pub selected: usize,
    pub alias: String,
    pub command: String,
    pub error: Option<String>,
    /// The alias whose removal waits for a second click.
    pub confirming: Option<String>,
}

#[derive(Debug, Clone)]
pub enum CommandMessage {
    Open,
    Query(String),
    Step(isize),
    /// Pastes the selected command.
    Submit,
    /// Pastes a command, pressing Enter after it when `run` is set.
    Paste { index: usize, run: bool },
    Edit(usize),
    Alias(String),
    Command(String),
    Save,
    Remove(String),
}

impl App {
    /// The commands the window lists, as positions in the library.
    pub(super) fn shown_commands(&self) -> Vec<usize> {
        self.palette.as_ref().map_or_else(Vec::new, |palette| filter(&self.commands, &palette.query))
    }

    pub(super) fn command_message(&mut self, message: CommandMessage) -> Task<Message> {
        if let CommandMessage::Open = message {
            self.close_forms();
            self.palette = Some(Palette::default());
            return operation::focus(query_input_id());
        }
        let shown = self.shown_commands();
        let Some(palette) = &mut self.palette else { return Task::none() };
        match message {
            CommandMessage::Open => {}
            CommandMessage::Query(query) => {
                palette.query = query;
                palette.selected = 0;
            }
            CommandMessage::Step(step) => {
                if !shown.is_empty() {
                    palette.selected = palette.selected.saturating_add_signed(step).min(shown.len() - 1);
                }
            }
            CommandMessage::Submit => {
                if let Some(&index) = shown.get(palette.selected) {
                    self.paste_command(index, false);
                }
            }
            CommandMessage::Paste { index, run } => self.paste_command(index, run),
            CommandMessage::Edit(index) => {
                if let Some(item) = self.commands.get(index) {
                    palette.alias.clone_from(&item.alias);
                    palette.command.clone_from(&item.command);
                    palette.error = None;
                    return operation::focus(alias_input_id());
                }
            }
            CommandMessage::Alias(alias) => {
                palette.alias = alias;
                palette.error = None;
            }
            CommandMessage::Command(command) => {
                palette.command = command;
                palette.error = None;
            }
            CommandMessage::Save => match SavedCommand::new(&palette.alias, &palette.command) {
                Ok(command) => {
                    upsert(&mut self.commands, command);
                    palette.alias.clear();
                    palette.command.clear();
                    self.save();
                }
                Err(error) => palette.error = Some(error),
            },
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

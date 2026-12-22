//! The menu beside the top bar's plus: which shell the new terminal starts with.

use std::path::Path;

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length};

use super::icons::{Icon, SMALL, icon};
use super::settings::{Section, SettingsMessage};
use super::style::{self, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT_SIZE};
use super::{App, Message};
use crate::shells::{self, ShellCommand, ShellOption};

const WIDTH: f32 = 230.0;
pub const CHANGE_DEFAULT: &str = "Change the default…";

/// A shell in the menu. The default one has no command: it starts as any new terminal does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellItem {
    pub name: String,
    pub command: Option<ShellCommand>,
}

fn stem(program: &str) -> String {
    Path::new(program).file_stem().map_or_else(|| program.to_owned(), |stem| stem.to_string_lossy().into_owned())
}

/// The shells found, with the default one marked, or put first when it is not among them.
/// `chosen` is the one from the settings, and `login` the system's, used without it.
fn items(found: Vec<ShellOption>, chosen: Option<&ShellCommand>, login: &str) -> Vec<ShellItem> {
    let is_default = |option: &ShellOption| match chosen {
        Some(chosen) => option.command == *chosen,
        None => stem(&option.command.program).eq_ignore_ascii_case(&stem(login)),
    };
    let default = found.iter().position(is_default);
    let other = default.is_none().then(|| ShellItem { name: chosen.map_or_else(|| stem(login), ShellCommand::to_line), command: None });
    let found = found.into_iter().enumerate().map(|(index, option)| ShellItem { name: option.name, command: (default != Some(index)).then_some(option.command) });
    other.into_iter().chain(found).collect()
}

impl App {
    /// Opens or closes the menu of shells.
    pub(super) fn toggle_shell_menu(&mut self) {
        let open = self.shell_menu.is_some();
        self.close_forms();
        if !open {
            self.shell_menu = Some(items(shells::available(), self.shell.as_ref(), &crate::sandbox::login_shell()));
        }
    }

    /// Opens the settings where the default shell is chosen.
    pub(super) fn open_shell_settings(&mut self) -> iced::Task<Message> {
        let open = self.update(Message::Settings(SettingsMessage::Open));
        iced::Task::batch([open, self.update(Message::Settings(SettingsMessage::Show(Section::Shell)))])
    }
}

fn shell_item(item: &ShellItem) -> Element<'_, Message> {
    let name = text(item.name.as_str()).size(TEXT_SIZE).wrapping(text::Wrapping::None);
    let mut line = row![icon(Icon::Prompt, SMALL, MUTED), container(name).clip(true).width(Length::Fill)].spacing(10).align_y(Alignment::Center);
    if item.command.is_none() {
        line = line.push(text("default").size(SMALL_TEXT_SIZE).color(FAINT));
    }
    let open = item.command.clone().map_or(Message::NewTab, Message::NewTabWith);
    button(line).padding([6, 10]).width(Length::Fill).style(style::item(false)).on_press(open).into()
}

pub fn shell_menu(items: &[ShellItem]) -> Element<'_, Message> {
    let change = row![icon(Icon::Gear, SMALL, MUTED), text(CHANGE_DEFAULT).size(TEXT_SIZE)].spacing(10).align_y(Alignment::Center);
    let change = button(change).padding([6, 10]).width(Length::Fill).style(style::item(false)).on_press(Message::ChooseShell);
    let shells = column(items.iter().map(shell_item)).spacing(2);
    container(column![shells, container(style::stripe(1.0, style::LINE)).padding([3, 0]), change].spacing(2)).width(WIDTH).padding(6).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(program: &str) -> ShellCommand {
        ShellCommand { program: program.to_owned(), args: Vec::new() }
    }

    fn found() -> Vec<ShellOption> {
        ["bash", "zsh"].map(|name| ShellOption { name: name.to_owned(), command: command(&format!("/bin/{name}")) }).into()
    }

    fn default_of(items: &[ShellItem]) -> Vec<&str> {
        items.iter().filter(|item| item.command.is_none()).map(|item| item.name.as_str()).collect()
    }

    #[test]
    fn one_shell_is_the_default() {
        let login = items(found(), None, "/usr/bin/zsh");
        assert_eq!((login.len(), default_of(&login)), (2, vec!["zsh"]));
        let chosen = items(found(), Some(&command("/bin/bash")), "/usr/bin/zsh");
        assert_eq!((chosen.len(), default_of(&chosen)), (2, vec!["bash"]));
    }

    #[test]
    fn a_default_that_is_not_listed_comes_first() {
        let own = ShellCommand { program: "/opt/nu".to_owned(), args: vec!["-l".to_owned()] };
        let items = items(found(), Some(&own), "/usr/bin/zsh");
        assert_eq!((items.len(), items[0].name.as_str(), default_of(&items)), (3, "/opt/nu -l", vec!["/opt/nu -l"]));
    }
}

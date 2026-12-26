//! The menu beside the top bar's plus: which shell the new terminal starts with.

use std::path::Path;

use iced::widget::{Id, button, column, container, row, text, tooltip};
use iced::{Alignment, Element, Length};

use super::icons::{Icon, SMALL, icon, tip, tool_id};
use super::modal;
use super::settings::{Section, SettingsMessage};
use super::style::{self, FAINT, MUTED, SMALL_TEXT_SIZE, TEXT_SIZE};
use super::window_frame::DIALOG_WIDTH;
use super::{App, Message};
use crate::sandbox::Isolation;
use crate::shells::{self, ShellCommand, ShellOption};
use crate::sudo::Problem;

const WIDTH: f32 = 250.0;
/// The size of the shield, whose colors want more room than a line does.
const ADMIN: f32 = 16.0;
/// What the shield beside a shell does.
pub const AS_ADMINISTRATOR: &str = "Open as administrator (sudo)";
pub const WINDOWS_SETTINGS: &str = "Open Windows settings";
pub const CHANGE_DEFAULT: &str = "Change the default…";

/// A shell in the menu. The default one has no command: it starts as any new terminal does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellItem {
    pub name: String,
    pub command: Option<ShellCommand>,
    /// The shell to start as an administrator, where that is possible.
    pub admin: Option<ShellCommand>,
}

pub fn stem(program: &str) -> String {
    Path::new(program).file_stem().map_or_else(|| program.to_owned(), |stem| stem.to_string_lossy().into_owned())
}

/// The shells found, with the default one marked, or put first when it is not among them.
/// `chosen` is the one from the settings, and `login` the system's, used without it. `admin`
/// tells whether they can start with an administrator's rights.
fn items(found: Vec<ShellOption>, chosen: Option<&ShellCommand>, login: &str, admin: bool) -> Vec<ShellItem> {
    let is_default = |option: &ShellOption| match chosen {
        Some(chosen) => option.command == *chosen,
        None => stem(&option.command.program).eq_ignore_ascii_case(&stem(login)),
    };
    let default = found.iter().position(is_default);
    let other = default.is_none().then(|| ShellItem {
        name: chosen.map_or_else(|| stem(login), ShellCommand::to_line),
        command: None,
        admin: admin.then(|| chosen.cloned().unwrap_or_else(|| ShellCommand { program: login.to_owned(), args: Vec::new() })),
    });
    let found = found.into_iter().enumerate().map(|(index, option)| ShellItem { name: option.name, admin: admin.then(|| option.command.clone()), command: (default != Some(index)).then_some(option.command) });
    other.into_iter().chain(found).collect()
}

impl App {
    /// Opens or closes the menu of shells.
    pub(super) fn toggle_shell_menu(&mut self) {
        let open = self.shell_menu.is_some();
        self.close_forms();
        if !open {
            let open = self.active_workspace().is_some_and(|workspace| workspace.record.isolation == Isolation::Full);
            let admin = open && crate::sudo::program().is_some();
            self.shell_menu = Some(items(shells::available(), self.shell.as_ref(), &crate::sandbox::login_shell(), admin));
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
    let line = button(line).padding([6, 10]).width(Length::Fill).style(style::item(false)).on_press(open);
    let Some(shell) = &item.admin else { return line.into() };
    let shield = button(icon(Icon::Admin, ADMIN, MUTED)).padding([6, 7]).style(style::item(false)).on_press(Message::NewAdminTab(shell.clone()));
    let shield = container(tooltip(shield, tip(text(AS_ADMINISTRATOR)), tooltip::Position::Right).gap(4)).id(admin_id(&item.name));
    row![line, shield].spacing(2).align_y(Alignment::Center).into()
}

/// Finds the shield of a shell, which has no text to find it by.
pub fn admin_id(shell: &str) -> Id {
    tool_id(&format!("admin:{shell}"))
}

/// Says why `sudo` opens no terminal, and what to do about it.
pub fn sudo_window<'a>(problem: Problem) -> Element<'a, Message> {
    let words = |words| text(words).size(TEXT_SIZE).color(MUTED);
    let (why, what) = match problem {
        Problem::Off => ("sudo is turned off in Windows.", "Turn on “Enable sudo” in the settings for developers and choose “Inline”. Then open the terminal again."),
        Problem::NotInline => ("sudo is not set to run in the same window.", "Choose “Inline” for sudo in the settings for developers. Then open the terminal again."),
        Problem::Forbidden => ("Your organization does not allow sudo to run in the same window.", "Ask the administrator of this computer."),
    };
    let settings = (problem != Problem::Forbidden).then(|| modal::main(WINDOWS_SETTINGS, Message::OpenSudoSettings));
    let buttons = row![modal::quiet("Cancel", Message::Escape)].push(settings);
    let body = column![modal::title("Open as administrator", ""), column![words(why), words(what)].spacing(4)];
    modal::modal(modal::parts(body, modal::footer(modal::hint(""), buttons)), DIALOG_WIDTH)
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
        let login = items(found(), None, "/usr/bin/zsh", false);
        assert_eq!((login.len(), default_of(&login)), (2, vec!["zsh"]));
        let chosen = items(found(), Some(&command("/bin/bash")), "/usr/bin/zsh", false);
        assert_eq!((chosen.len(), default_of(&chosen)), (2, vec!["bash"]));
    }

    #[test]
    fn a_default_that_is_not_listed_comes_first() {
        let own = ShellCommand { program: "/opt/nu".to_owned(), args: vec!["-l".to_owned()] };
        let items = items(found(), Some(&own), "/usr/bin/zsh", true);
        assert_eq!(items[0].admin, Some(own), "also as an administrator");
        assert_eq!(items[1].admin, Some(command("/bin/bash")));
        assert_eq!((items.len(), items[0].name.as_str(), default_of(&items)), (3, "/opt/nu -l", vec!["/opt/nu -l"]));
    }
}

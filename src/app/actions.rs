//! What the search window offers to do besides saved commands and open terminals.

use iced::Task;

use super::file_panel::{GitView, PanelMode};
use super::icons::Icon;
use super::settings::SettingsMessage;
use super::{App, Message};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewTerminal,
    Files,
    Changes,
    History,
    Commit,
    Pull,
    Push,
    Branches,
    Environment,
    AddFolder,
    AddSsh,
    LargerText,
    SmallerText,
    Settings,
}

impl Action {
    const ALL: [Self; 14] = [
        Self::NewTerminal,
        Self::Files,
        Self::Changes,
        Self::History,
        Self::Commit,
        Self::Pull,
        Self::Push,
        Self::Branches,
        Self::Environment,
        Self::AddFolder,
        Self::AddSsh,
        Self::LargerText,
        Self::SmallerText,
        Self::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::NewTerminal => "New terminal",
            Self::Files => "Show files",
            Self::Changes => "Show changes",
            Self::History => "Show history",
            Self::Commit => "Commit",
            Self::Pull => "Pull",
            Self::Push => "Push",
            Self::Branches => "Branches",
            Self::Environment => "Environment",
            Self::AddFolder => "Add a workspace",
            Self::AddSsh => "Add an SSH bookmark",
            Self::LargerText => "Larger text",
            Self::SmallerText => "Smaller text",
            Self::Settings => "Settings",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::NewTerminal | Self::AddFolder | Self::AddSsh | Self::LargerText => Icon::Plus,
            Self::Files => Icon::Folder,
            Self::Changes => Icon::Pencil,
            Self::History | Self::Commit => Icon::Commit,
            Self::Pull => Icon::Pull,
            Self::Push => Icon::Push,
            Self::Branches => Icon::Branch,
            Self::Environment => Icon::Sliders,
            Self::SmallerText => Icon::Minus,
            Self::Settings => Icon::Gear,
        }
    }

    /// The keys that do the same without the window.
    pub fn keys(self) -> Option<&'static str> {
        match self {
            Self::NewTerminal => Some("Ctrl+Shift+T"),
            Self::LargerText => Some("Ctrl+Shift+Plus"),
            Self::SmallerText => Some("Ctrl+Shift+Minus"),
            _ => None,
        }
    }

    /// Whether it works on the shown workspace, whose name then stands beside it.
    pub fn in_workspace(self) -> bool {
        !matches!(self, Self::AddFolder | Self::AddSsh | Self::LargerText | Self::SmallerText | Self::Settings)
    }
}

impl App {
    /// The actions that make sense for what is shown.
    pub(super) fn actions(&self) -> impl Iterator<Item = Action> {
        let workspace = self.active_workspace();
        let shown = workspace.is_some();
        // A bookmark's terminal runs elsewhere, so local files and variables do not apply.
        let local = workspace.is_some_and(|workspace| workspace.record.ssh.is_none());
        let running = local && workspace.is_some_and(|workspace| workspace.tabs.is_some());
        let git = running && workspace.is_some_and(|workspace| workspace.git.is_some());
        Action::ALL.into_iter().filter(move |action| match action {
            Action::NewTerminal => shown,
            Action::Environment => local,
            Action::Files => running,
            Action::Changes | Action::History | Action::Commit | Action::Pull | Action::Push | Action::Branches => git,
            Action::AddFolder | Action::AddSsh | Action::LargerText | Action::SmallerText | Action::Settings => true,
        })
    }

    /// Opens the file panel at one of its views.
    fn show_panel(&mut self, message: Message) -> Task<Message> {
        if !self.files_open {
            self.toggle_files();
        }
        Task::batch([self.update(message), self.refresh_active_git()])
    }

    pub(super) fn run_action(&mut self, action: Action) -> Task<Message> {
        self.close_forms();
        match action {
            Action::Files => self.show_panel(Message::SetPanelMode(PanelMode::Files)),
            Action::Changes => self.show_panel(Message::SetGitView(GitView::Changes)),
            Action::History => self.show_panel(Message::SetGitView(GitView::History)),
            Action::NewTerminal => self.update(Message::NewTab),
            Action::Commit => self.update(Message::OpenCommitDialog),
            Action::Pull => self.update(Message::GitPull),
            Action::Push => self.update(Message::GitPush),
            Action::Branches => self.update(Message::OpenBranches),
            Action::Environment => self.update(Message::OpenEnvDialog),
            Action::AddFolder => self.update(Message::StartAddWorkspace),
            Action::AddSsh => self.update(Message::StartAddSsh),
            Action::Settings => self.update(Message::Settings(SettingsMessage::Open)),
            Action::LargerText | Action::SmallerText => {
                let step = if action == Action::LargerText { 1.0 } else { -1.0 };
                self.zoom(self.font_size + step);
                Task::none()
            }
        }
    }
}

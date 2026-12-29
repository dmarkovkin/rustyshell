//! Everything that can happen to the application.

use std::path::PathBuf;
use std::sync::Arc;

use super::access::AccessMessage;
use super::commands::CommandMessage;
use super::links::LinkMessage;
use super::rename::RenameMessage;
use super::settings::SettingsMessage;
use super::file_panel::{GitView, PanelMode};
use crate::changes::ChangeSet;
use crate::git::GitStatus;
use crate::graph::{Graph, Scope};
use crate::preview::load::Content;
use crate::sandbox::Isolation;
use crate::terminal::view::Action;
use crate::terminal::{TerminalEvent, TerminalId};

#[derive(Debug, Clone)]
pub enum Message {
    Terminal(TerminalEvent),
    View(Action),
    NewTab,
    /// Opens a terminal with a shell other than the default.
    NewTabWith(crate::shells::ShellCommand),
    /// Opens a terminal with this shell and an administrator's rights.
    NewAdminTab(crate::shells::ShellCommand),
    /// Opens the settings of Windows where `sudo` is turned on.
    OpenSudoSettings,
    ToggleShellMenu,
    /// Opens the settings at the default shell.
    ChooseShell,
    /// Opens a terminal in a workspace, whichever is shown.
    NewTabIn(u64),
    /// Shows a terminal of any workspace.
    FocusTab(TerminalId),
    CloseTab(TerminalId),
    /// The terminals a close, a removal or a change of level waited for have ended, or have not.
    TerminalsEnded { after: super::terminal_events::AfterEnd, ended: Vec<TerminalId>, result: Result<(), String> },
    SelectWorkspace(u64),
    /// The groups of workspaces, and the menus of the sidebar.
    Groups(super::groups::GroupMessage),
    /// Dragging workspaces to other slots of the sidebar.
    Slots(super::slots::SlotMessage),
    RemoveWorkspace(u64),
    StartAddWorkspace,
    /// Closes whatever form or search is open.
    Escape,
    PathChanged(String),
    CompletePath,
    /// Enter in the search window, with Ctrl held to also run what it pastes.
    Enter { run: bool },
    /// An arrow key in a list: the search window's or the suggested folders.
    StepSelection(isize),
    PickSuggestion(String),
    BrowseFolder,
    FolderPicked(Result<Option<PathBuf>, String>),
    SubmitWorkspace,
    StartAddSsh,
    /// Opens the form that changes a bookmark.
    EditSsh(u64),
    SshUserChanged(String),
    SshTargetChanged(String),
    SubmitSsh,
    SshKey(Option<PathBuf>),
    /// The folder typed in the SSH form to look for keys in.
    SshFolderChanged(String),
    AddSshFolder,
    BrowseSshFolder,
    SshFolderPicked(Result<Option<PathBuf>, String>),
    RemoveSshFolder(PathBuf),
    FormIsolation(Isolation),
    ToggleLevelMenu(u64, super::level_menu::Place),
    /// Shows or hides a workspace's terminals in the sidebar.
    ToggleCollapsed(u64),
    OpenEnvDialog,
    EnvInputChanged(String),
    AddVariable,
    RemoveVariable { workspace: u64, name: String },
    SetIsolation { workspace: u64, level: Isolation },
    /// The user agreed that the change of level closes the terminals.
    ConfirmLevel,
    ScaleChanged(f32),
    ToggleFiles,
    RefreshFiles,
    /// The folders of a workspace's tree, read again.
    TreeScanned { workspace: u64, scanned: crate::preview::tree::Scanned },
    FileClicked(usize),
    ToggleSearch,
    SearchChanged(String),
    SearchNext,
    SearchPrevious,
    SetPanelMode(PanelMode),
    GitStatusLoaded { workspace: u64, status: Option<GitStatus> },
    HistoryLoaded { workspace: u64, history: Result<Arc<Graph>, String> },
    SetGraphScope(Scope),
    SetGitView(GitView),
    ChangesLoaded { workspace: u64, changes: Result<ChangeSet, String> },
    /// A row of the changes list: all changes first, then each file.
    ChangeClicked(usize),
    DiffLoaded { workspace: u64, request: u64, diff: Result<Arc<Vec<crate::preview::Line>>, String> },
    GitPull,
    /// Asks before it pushes.
    GitPush,
    ConfirmPush,
    OpenBranches,
    BranchesLoaded { workspace: u64, branches: Result<Vec<crate::git::Branch>, String> },
    SwitchBranch(crate::git::Branch),
    NewBranchChanged(String),
    /// Makes the branch named in the branch window and switches to it.
    CreateBranch,
    OpenCommitDialog,
    CommitMessageChanged(String),
    CommitNameChanged(String),
    CommitEmailChanged(String),
    /// The author in the user's git settings, read for the commit window.
    CommitAuthorLoaded { workspace: u64, name: Option<String>, email: Option<String> },
    CommitChangesLoaded { workspace: u64, changes: Result<ChangeSet, String> },
    /// A file of the commit window, by its path: left out, or back in.
    CommitToggleFile(String),
    CommitToggleAll,
    SubmitCommit,
    OpenKeysDialog,
    GenerateKey,
    BrowseKey,
    KeyPicked(Result<Option<PathBuf>, String>),
    CopyText(String),
    Commands(CommandMessage),
    Settings(SettingsMessage),
    /// The access window of a workspace's sandbox.
    Access(AccessMessage),
    Rename(RenameMessage),
    /// The files on a bookmark's server.
    Remote(super::remote::RemoteMessage),
    /// The ports a bookmark forwards.
    Ports(super::ports_view::PortsMessage),
    /// Connects a terminal again whose `ssh` failed or lost its server.
    Reconnect(TerminalId),
    /// What the terminals' Claude Codes report now.
    Usage(crate::usage::Report),
    /// Time to show how long terminals have been working or waiting.
    Tick,
    Link(LinkMessage),
    ToggleKeepAwake,
    Resize(super::resize::ResizeMessage),
    /// The window got the keyboard back, and the desktop's look may have changed meanwhile.
    AskDesktop,
    DesktopLight(bool),
    /// The window's own frame and its closing.
    Window(super::window_frame::WindowMessage),
    /// Opens the selected file in the program the system associates with it.
    OpenExternally,
    /// Opens the chosen folder of the tree, or the workspace's, in the file manager.
    OpenFolder,
    /// Shows or hides the programs to open the folder in; with one, opens it there.
    ToggleOpenMenu,
    /// Opens the folder in a program of the user's list, by its place there.
    OpenFolderIn(usize),
    LargeSearchDone { workspace: u64, step: u64, result: Result<Option<Vec<crate::preview::search::Match>>, String> },
    FileLoaded { workspace: u64, request: u64, content: Content },
    /// The file of a workspace that a printed path names, after a look for it.
    PathFound { workspace: u64, line: Option<usize>, found: Result<std::path::PathBuf, String> },
}

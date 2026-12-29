//! How messages change the application.

use iced::Task;

use super::commands::CommandMessage;
use super::file_panel::FilePanel;
use super::file_panel::{GitView, PanelMode};
use super::terminal_events::AfterEnd;
use super::{App, Message};
use crate::preview::load::load;
use crate::sandbox::Isolation;
use crate::terminal::input::Shortcut;
use crate::terminal::view::Action;
use crate::terminal::{Launch, TerminalId};

pub(super) const DEFAULT_FONT_SIZE: f32 = 14.0;
pub(super) const MIN_FONT_SIZE: f32 = 8.0;
pub(super) const MAX_FONT_SIZE: f32 = 32.0;

impl App {
    fn set_panel_mode(&mut self, mode: PanelMode) -> Task<Message> {
        let Some(panel) = self.active.and_then(|index| self.workspaces[index].files.as_mut()) else {
            return Task::none();
        };
        panel.mode = mode;
        panel.viewer.search = None;
        self.history_if_shown()
    }

    /// Reloads what the git view shows, the history or the changes, when it is showing.
    fn history_if_shown(&self) -> Task<Message> {
        let panel = self.active_workspace().and_then(|item| item.files.as_ref()).filter(|_| self.files_open);
        match panel {
            Some(panel) if panel.mode == PanelMode::Git && panel.git_view == GitView::Changes => self.load_changes(),
            Some(panel) if panel.mode == PanelMode::Git => self.load_history(),
            _ => Task::none(),
        }
    }

    /// A terminal finished something, which may have been a pull or a commit.
    pub(super) fn after_terminal_change(&self, index: usize) -> Task<Message> {
        let history = if self.active == Some(index) { self.history_if_shown() } else { Task::none() };
        Task::batch([self.refresh_git(index), history])
    }

    /// Builds the active workspace's tree the first time the panel shows it.
    fn ensure_file_panel(&mut self) {
        if !self.files_open {
            return;
        }
        let Some(workspace) = self.active.and_then(|index| self.workspaces.get_mut(index)) else {
            return;
        };
        // A bookmark's panel shows the server's files.
        if workspace.record.ssh.is_some() {
            return;
        }
        let scan = match &mut workspace.files {
            Some(panel) => panel.tree.scan(),
            files @ None => {
                *files = Some(FilePanel::new(workspace.record.directory.clone()));
                return;
            }
        };
        // Read again away from the window: many open folders take a while to list.
        let id = workspace.record.id;
        self.defer(crate::background::task(move || scan.run(), move |scanned| Message::TreeScanned { workspace: id, scanned }));
    }

    /// Shows the folders as they were just read, or reads them again if the tree changed meanwhile.
    fn tree_scanned(&mut self, workspace: u64, scanned: crate::preview::tree::Scanned) {
        let item = self.workspaces.iter_mut().find(|item| item.record.id == workspace);
        let Some(panel) = item.and_then(|item| item.files.as_mut()) else { return };
        if !panel.tree.apply(scanned) {
            let scan = panel.tree.scan();
            self.defer(crate::background::task(move || scan.run(), move |scanned| Message::TreeScanned { workspace, scanned }));
        }
    }

    /// Shows or hides the panel: one for all local folders, and one of its own for a bookmark.
    pub(super) fn toggle_files(&mut self) {
        if let Some(index) = self.active.filter(|index| self.workspaces[*index].record.ssh.is_some()) {
            self.toggle_remote(index);
            return;
        }
        self.files_open = !self.files_open;
        self.ensure_file_panel();
    }

    /// Opens a clicked file. Reading happens off the UI thread.
    fn click_file(&mut self, index: usize) -> Task<Message> {
        let Some(workspace) = self.active.and_then(|active| self.workspaces.get_mut(active)) else {
            return Task::none();
        };
        let id = workspace.record.id;
        let Some(panel) = &mut workspace.files else { return Task::none() };
        let Some(path) = panel.tree.click(index) else { return Task::none() };
        let request = panel.viewer.next();
        crate::background::task(move || load(&path), move |content| Message::FileLoaded {
            workspace: id,
            request,
            content,
        })
    }

    pub(super) fn select_workspace(&mut self, index: usize) {
        self.add_form = None;
        self.ssh_form = None;
        self.active = Some(index);
        self.confirming_removal = None;
        self.level_menu = None;
        self.item_menu = None;
        self.shell_menu = None;
        self.workspaces[index].record.opened = Some(crate::usage::now());
        self.ensure_file_panel();
        if self.workspaces[index].tabs.is_none() {
            self.open_terminal(Launch::default());
        }
        self.sync_visibility();
        self.save();
    }

    /// Shows a terminal, whichever workspace it belongs to.
    fn focus_tab(&mut self, id: TerminalId) -> Task<Message> {
        let Some((workspace, tab)) = self.locate(id) else { return Task::none() };
        let other = self.active != Some(workspace);
        if other {
            self.select_workspace(workspace);
        }
        if let Some(tabs) = self.active_tabs_mut() {
            tabs.select(tab);
        }
        self.sync_visibility();
        if other { Task::batch([self.refresh_git(workspace), self.history_if_shown()]) } else { Task::none() }
    }

    pub(super) fn step_workspace(&mut self, forward: bool) {
        let count = self.workspaces.len();
        if count == 0 {
            return;
        }
        let current = self.active.unwrap_or(0);
        let step = if forward { 1 } else { count - 1 };
        self.select_workspace((current + step) % count);
    }

    /// Removing ends a workspace's terminals and loses a bookmark, so those ask first.
    fn remove_workspace(&mut self, id: u64) {
        let Some(index) = self.workspaces.iter().position(|workspace| workspace.record.id == id) else {
            return;
        };
        let workspace = &self.workspaces[index];
        let needs_asking = workspace.tabs.is_some() || workspace.record.ssh.is_some();
        if needs_asking && self.confirming_removal != Some(id) {
            self.confirming_removal = Some(id);
            return;
        }
        self.confirming_removal = None;
        let running: Vec<TerminalId> = self.workspaces[index].tabs.iter().flat_map(|tabs| tabs.iter().map(|tab| tab.id)).collect();
        self.end_terminals(running, AfterEnd::RemoveWorkspace(id));
    }

    /// Takes away a workspace whose terminals have ended.
    pub(super) fn finish_removal(&mut self, index: usize) {
        let removed = self.workspaces.remove(index);
        self.docker.stop(removed.record.id);
        self.level_change = self.level_change.filter(|(id, _)| *id != removed.record.id);
        self.forget_terminals(removed.tabs.iter().flat_map(|tabs| tabs.iter().map(|tab| tab.id)).collect::<Vec<_>>());
        self.active = match self.active {
            _ if self.workspaces.is_empty() => None,
            Some(active) if active > index => Some(active - 1),
            Some(active) => Some(active.min(self.workspaces.len() - 1)),
            None => None,
        };
        self.sync_visibility();
        self.save();
    }

    /// Changes a workspace's level, at once or after a question: running terminals cannot
    /// change their sandbox, so they are closed.
    fn set_isolation(&mut self, id: u64, level: Isolation) {
        self.level_menu = None;
        let Some(index) = self.workspaces.iter().position(|workspace| workspace.record.id == id) else {
            return;
        };
        if self.workspaces[index].record.isolation == level {
            return;
        }
        if self.workspaces[index].tabs.is_some() {
            self.close_forms();
            self.level_change = Some((id, level));
            return;
        }
        self.change_level(id, level);
    }

    fn change_level(&mut self, id: u64, level: Isolation) {
        let Some(workspace) = self.workspaces.iter().find(|workspace| workspace.record.id == id) else { return };
        let tabs = &workspace.tabs;
        let running: Vec<TerminalId> = tabs.iter().flat_map(|tabs| tabs.iter().map(|tab| tab.id)).collect();
        self.end_terminals(running, AfterEnd::SetIsolation { workspace: id, level, reopen: tabs.is_some() });
    }

    fn confirm_level(&mut self) {
        if let Some((id, level)) = self.level_change.take() {
            self.change_level(id, level);
        }
    }

    /// Ends a workspace's terminals and starts one again, in a sandbox built from its access as
    /// it is now: a sandbox gets its folders and its Docker socket only when it starts.
    pub(super) fn restart_terminals(&mut self, id: u64) {
        let Some(workspace) = self.workspaces.iter().find(|workspace| workspace.record.id == id) else { return };
        let Some(tabs) = &workspace.tabs else { return };
        let running: Vec<TerminalId> = tabs.iter().map(|tab| tab.id).collect();
        let level = workspace.record.isolation;
        self.end_terminals(running, AfterEnd::SetIsolation { workspace: id, level, reopen: true });
    }

    /// Moves a workspace whose terminals have ended to its new level.
    pub(super) fn finish_isolation(&mut self, index: usize, level: Isolation, was_running: bool) {
        let workspace = &mut self.workspaces[index];
        let stopped = workspace.tabs.take();
        workspace.record.isolation = level;
        workspace.record.opened = Some(crate::usage::now());
        workspace.error = None;
        // The terminals are gone; a new one starts the proxy at the new level, if it has one.
        let id = workspace.record.id;
        self.docker.stop(id);
        self.forget_terminals(stopped.iter().flat_map(|tabs| tabs.iter().map(|tab| tab.id)).collect::<Vec<_>>());
        self.save();
        if was_running && self.active == Some(index) {
            self.open_terminal(Launch::default());
        }
        self.sync_visibility();
    }

    pub(super) fn zoom(&mut self, size: f32) {
        self.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.save();
    }

    /// Has `task` run with whatever the message at hand brings, for work started where no
    /// task can be returned.
    pub(super) fn defer(&mut self, task: Task<Message>) {
        self.deferred.push(task);
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.react(message);
        if self.deferred.is_empty() {
            return task;
        }
        Task::batch(self.deferred.drain(..).chain([task]))
    }

    fn react(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TerminalsEnded { after, ended, result } => self.terminals_ended(after, ended, result),
            Message::TreeScanned { workspace, scanned } => self.tree_scanned(workspace, scanned),
            Message::Terminal(event) => {
                let trigger = self.git_trigger(&event);
                self.handle_terminal_event(event);
                if let Some(index) = trigger {
                    return self.after_terminal_change(index);
                }
            }
            Message::View(Action::Shortcut(Shortcut::Search)) => return self.toggle_search(),
            Message::View(Action::Shortcut(Shortcut::Commands)) => {
                return self.command_message(CommandMessage::Open);
            }
            Message::View(Action::OpenPath(path)) => return self.open_printed_path(path),
            Message::PathFound { workspace, line, found } => return self.show_printed(workspace, line, found),
            Message::View(action) => self.handle_action(action),
            Message::NewTab => {
                self.close_forms();
                self.open_terminal(Launch::default());
            }
            Message::NewTabWith(shell) => {
                self.close_forms();
                self.open_terminal(Launch { program: Some((shell.program, shell.args)), ..Launch::default() });
            }
            Message::NewAdminTab(shell) => self.open_as_administrator(&shell),
            Message::OpenSudoSettings => {
                self.close_forms();
                if let Err(error) = crate::sudo::open_settings() {
                    self.notice = Some(format!("Cannot open the settings: {error}"));
                }
            }
            Message::ToggleShellMenu => self.toggle_shell_menu(),
            Message::ChooseShell => return self.open_shell_settings(),
            Message::NewTabIn(id) => {
                let Some(index) = self.workspaces.iter().position(|workspace| workspace.record.id == id) else { return Task::none() };
                self.close_forms();
                // Choosing a workspace without terminals opens its first one.
                let running = self.workspaces[index].tabs.is_some();
                self.select_workspace(index);
                if running {
                    self.open_terminal(Launch::default());
                }
                return Task::batch([self.refresh_git(index), self.history_if_shown()]);
            }
            Message::ToggleCollapsed(id) => {
                if let Some(item) = self.workspaces.iter_mut().find(|item| item.record.id == id) {
                    item.record.collapsed = !item.record.collapsed;
                    self.save();
                }
            }
            Message::CloseTab(id) => self.close_tab_by_user(id),
            Message::FocusTab(id) => {
                self.close_forms();
                return self.focus_tab(id);
            }
            Message::SelectWorkspace(id) => {
                let index = self.workspaces.iter().position(|workspace| workspace.record.id == id);
                if let Some(index) = index {
                    self.select_workspace(index);
                    return Task::batch([self.refresh_git(index), self.history_if_shown()]);
                }
            }
            Message::RemoveWorkspace(id) => self.remove_workspace(id),
            Message::Slots(message) => self.slot_message(message),
            Message::Groups(message) => return self.group_message(message),
            Message::StartAddWorkspace => return self.start_add_workspace(),
            Message::StartAddSsh => return self.start_add_ssh(),
            Message::Escape if self.palette.as_ref().is_some_and(|palette| palette.editor.is_some()) => return self.command_message(CommandMessage::Back),
            Message::Escape => self.release_keyboard(),
            // A question of a sandbox may lie over this one.
            Message::Enter { .. } if self.level_change.is_some() => {
                if self.approvals.is_empty() {
                    self.confirm_level();
                }
            }
            Message::Enter { .. } if self.push_question.is_some() => {
                if self.approvals.is_empty() {
                    self.push();
                }
            }
            Message::Enter { run } => return self.command_message(CommandMessage::Submit { run }),
            Message::AskDesktop => return crate::background::task(crate::look::desktop_is_light, Message::DesktopLight),
            Message::DesktopLight(light) => self.desktop_is_light(light),
            Message::Window(message) => return self.window_message(message),
            Message::PathChanged(path) => self.path_changed(path),
            Message::CompletePath => return self.complete_path(),
            Message::StepSelection(step) => return self.step_selection(step),
            Message::PickSuggestion(path) => return self.pick_suggestion(path),
            Message::BrowseFolder => return self.browse_folder(),
            Message::FolderPicked(result) => self.folder_picked(result),
            Message::SubmitWorkspace => self.submit_workspace(),
            Message::EditSsh(id) => return self.edit_ssh(id),
            Message::SshTargetChanged(target) => self.ssh_target_changed(target),
            Message::SshUserChanged(user) => {
                if let Some(form) = &mut self.ssh_form {
                    form.user = user;
                    form.error = None;
                }
            }
            Message::SubmitSsh => self.submit_ssh(),
            Message::SshKey(key) => {
                if let Some(form) = &mut self.ssh_form {
                    form.key = key;
                }
            }
            Message::SshFolderChanged(folder) => {
                if let Some(form) = &mut self.ssh_form {
                    form.folder = folder;
                    form.folder_error = None;
                }
            }
            Message::AddSshFolder => self.add_ssh_folder(None),
            Message::BrowseSshFolder => return self.browse_ssh_folder(),
            Message::SshFolderPicked(result) => self.ssh_folder_picked(result),
            Message::RemoveSshFolder(folder) => self.remove_ssh_folder(&folder),
            Message::ToggleSearch => return self.toggle_search(),
            Message::SearchChanged(query) => return self.search_changed(query),
            Message::LargeSearchDone { workspace, step, result } => self.large_search_done(workspace, step, result),
            Message::SearchNext => self.step_search(true),
            Message::SearchPrevious => self.step_search(false),
            Message::FormIsolation(level) => {
                if let Some(form) = &mut self.add_form {
                    form.isolation = level;
                    form.error = None;
                }
            }
            Message::ToggleLevelMenu(id, place) => self.toggle_level_menu(id, place),
            Message::Access(message) => return self.access_message(message),
            Message::OpenEnvDialog => return self.open_env_dialog(),
            Message::EnvInputChanged(text) => {
                self.env_input.text = text;
                self.env_input.error = None;
            }
            Message::AddVariable => self.add_variable(),
            Message::RemoveVariable { workspace, name } => self.remove_variable(workspace, &name),
            Message::SetIsolation { workspace, level } => self.set_isolation(workspace, level),
            Message::ConfirmLevel => self.confirm_level(),
            Message::ScaleChanged(scale) => self.scale = scale,
            Message::ToggleFiles => {
                self.toggle_files();
                return self.refresh_active_git();
            }
            Message::RefreshFiles => {
                self.ensure_file_panel();
                return Task::batch([self.refresh_active_git(), self.history_if_shown()]);
            }
            Message::FileClicked(index) => return self.click_file(index),
            Message::SetPanelMode(mode) => return self.set_panel_mode(mode),
            Message::SetGraphScope(scope) => {
                if let Some(panel) = self.active_panel_mut() {
                    panel.scope = scope;
                }
                return self.history_if_shown();
            }
            Message::SetGitView(view) => {
                if let Some(panel) = self.active_panel_mut() {
                    panel.git_view = view;
                    panel.mode = PanelMode::Git;
                    panel.viewer.search = None;
                }
                return self.history_if_shown();
            }
            Message::ChangesLoaded { workspace, changes } => return self.changes_loaded(workspace, changes),
            Message::ChangeClicked(row) => return self.click_change(row),
            Message::DiffLoaded { workspace, request, diff } => self.diff_loaded(workspace, request, diff),
            Message::GitStatusLoaded { workspace, status } => {
                if let Some(item) = self.workspaces.iter_mut().find(|item| item.record.id == workspace) {
                    item.git = status;
                }
            }
            Message::HistoryLoaded { workspace, history } => {
                let item = self.workspaces.iter_mut().find(|item| item.record.id == workspace);
                if let Some(panel) = item.and_then(|item| item.files.as_mut()) {
                    panel.history = Some(history);
                }
            }
            Message::GitPull => self.pull(),
            Message::GitPush => self.ask_to_push(),
            Message::ConfirmPush => self.push(),
            Message::OpenBranches => return self.open_branches(),
            Message::BranchesLoaded { workspace, branches } => {
                if let Some(dialog) = self.branch_dialog.as_mut().filter(|dialog| dialog.workspace == workspace) {
                    dialog.branches = Some(branches);
                }
            }
            Message::SwitchBranch(branch) => self.switch_branch(&branch),
            Message::NewBranchChanged(name) => {
                if let Some(dialog) = &mut self.branch_dialog {
                    dialog.new_name = name;
                    dialog.error = None;
                }
            }
            Message::CreateBranch => self.create_branch(),
            Message::OpenCommitDialog => return self.open_commit_dialog(),
            Message::CommitMessageChanged(text) => {
                if let Some(dialog) = &mut self.commit_dialog {
                    dialog.message = text;
                    dialog.error = None;
                }
            }
            Message::CommitNameChanged(name) => {
                if let Some(dialog) = &mut self.commit_dialog {
                    dialog.name = name;
                    dialog.author_edited.0 = true;
                    dialog.error = None;
                }
            }
            Message::CommitEmailChanged(email) => {
                if let Some(dialog) = &mut self.commit_dialog {
                    dialog.email = email;
                    dialog.author_edited.1 = true;
                    dialog.error = None;
                }
            }
            Message::CommitAuthorLoaded { workspace, name, email } => self.commit_author_loaded(workspace, name, email),
            Message::CommitChangesLoaded { workspace, changes } => {
                if let Some(dialog) = self.commit_dialog.as_mut().filter(|dialog| dialog.workspace == workspace) {
                    dialog.changes = Some(changes);
                }
            }
            Message::CommitToggleFile(path) => {
                if let Some(dialog) = &mut self.commit_dialog {
                    if !dialog.excluded.remove(&path) {
                        dialog.excluded.insert(path);
                    }
                    dialog.error = None;
                }
            }
            Message::CommitToggleAll => {
                if let Some(dialog) = &mut self.commit_dialog {
                    dialog.toggle_all();
                    dialog.error = None;
                }
            }
            Message::SubmitCommit => self.submit_commit(),
            Message::OpenKeysDialog => self.open_keys_dialog(),
            Message::GenerateKey => self.generate_key(),
            Message::BrowseKey => return self.browse_key(),
            Message::KeyPicked(result) => self.key_picked(result),
            Message::CopyText(text) => return iced::clipboard::write(text),
            Message::Commands(message) => return self.command_message(message),
            Message::Settings(message) => return self.settings_message(message),
            Message::Rename(message) => return self.rename_message(message),
            Message::Remote(message) => return self.remote_message(message),
            Message::Ports(message) => return self.ports_message(message),
            Message::Reconnect(id) => self.reconnect(id),
            Message::Link(message) => self.link_message(message),
            Message::Usage(usage) => {
                for tab in self.workspaces.iter_mut().filter_map(|workspace| workspace.tabs.as_mut()).flat_map(|tabs| tabs.iter_mut()) {
                    let waited = tab.waits();
                    tab.asked = usage.asking.get(&tab.id).copied().unwrap_or(0);
                    if tab.waits() != waited {
                        tab.since = std::time::Instant::now();
                    }
                }
                self.usage = usage;
            }
            // The times come from the clock; the message only has them drawn again.
            Message::Tick => {}
            Message::OpenExternally => {
                let selected = self.active_workspace().and_then(|item| item.files.as_ref()).and_then(|panel| panel.tree.selected()).map(std::path::Path::to_path_buf);
                if let Some(path) = selected {
                    self.notice = crate::opener::open_file(&path).err();
                }
            }
            Message::OpenFolder => {
                if let Some(panel) = self.active_panel_mut() {
                    panel.open_menu = false;
                    let (folder, root) = (panel.chosen_folder().to_path_buf(), panel.tree.root().to_path_buf());
                    self.notice = crate::opener::open_folder(&folder, &root).err();
                }
            }
            Message::ToggleOpenMenu => {
                if self.folder_programs.len() == 1 {
                    return self.update(Message::OpenFolderIn(0));
                }
                if let Some(panel) = self.active_panel_mut() {
                    panel.open_menu = !panel.open_menu;
                }
            }
            Message::OpenFolderIn(index) => {
                let program = self.folder_programs.get(index).cloned();
                if let (Some(program), Some(panel)) = (program, self.active_panel_mut()) {
                    panel.open_menu = false;
                    let (folder, root) = (panel.chosen_folder().to_path_buf(), panel.tree.root().to_path_buf());
                    self.notice = crate::opener::open_folder_in(&program, &folder, &root).err();
                }
            }
            Message::Resize(message) => self.resize_message(message),
            Message::ToggleKeepAwake => {
                self.keep_awake = match self.keep_awake.take() {
                    Some(_) => None,
                    None => crate::awake::KeepAwake::start().map_err(|error| self.notice = Some(error)).ok(),
                };
            }
            Message::FileLoaded { workspace, request, content } => {
                let target = self.workspaces.iter_mut().find(|item| item.record.id == workspace);
                if let Some(viewer) = target.and_then(super::Workspace::viewer_mut)
                    && viewer.request == request
                {
                    viewer.content = Some(content);
                }
            }
        }
        Task::none()
    }
}

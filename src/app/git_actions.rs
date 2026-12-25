//! Git in the panel: reading status and history, and pull and commit in a terminal tab.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use iced::Task;
use iced::widget::operation;

use super::git_dialogs::{BranchDialog, CommitDialog, KeysDialog, commit_input_id, new_branch_input_id};
use super::{App, Message};
use crate::changes::{self, ChangeSet, MAX_NEW_IN_ALL};
use crate::folder_dialog::pick_file;
use crate::git::{self, graph_arguments, parse_status, status_arguments};
use crate::graph::{self as history, Scope};
use crate::keys;
use crate::sandbox::Isolation;
use crate::terminal::{Launch, TerminalId};

/// How long, in characters, the paths left out of a commit may be together. Windows limits a
/// command line to 32767 characters.
const MAX_LEFT_OUT: usize = 24_000;

/// The file a terminal's folder holds for the git command typed into it.
const GIT_SCRIPT: &str = "git";

/// The author the commit window starts with: the user's global git settings when they name one,
/// otherwise the one entered last.
pub(super) fn author(global: Option<String>, last: Option<&String>) -> String {
    global.or_else(|| last.cloned()).unwrap_or_default()
}

pub(super) fn read_changes(prefix: Command, status: Command) -> Result<ChangeSet, String> {
    let prefix = git::run(prefix)?;
    let output = git::run(status)?;
    Ok(ChangeSet::new(changes::parse_status(&output, prefix.trim_end_matches(['\n', '\r']))))
}

impl App {
    /// A `git` command for a workspace, run at the workspace's isolation level. A repository
    /// can make git run commands, so a sandboxed one must not be read from outside.
    pub(super) fn git_command(&self, index: usize, arguments: Vec<String>) -> Option<Command> {
        let record = &self.workspaces.get(index)?.record;
        if record.ssh.is_some() {
            return None;
        }
        let sandboxed = record.isolation != Isolation::Full;
        let launch = Launch {
            program: Some((git::program(sandboxed).to_owned(), arguments)),
            directory: Some(record.directory.clone()),
            env: Vec::new(),
        };
        let launch = self.isolate(record, launch, None, false).ok()?;
        let (program, arguments) = launch.program?;
        let mut command = crate::background::command(program);
        command.args(arguments).envs(launch.env);
        if let Some(directory) = launch.directory {
            command.current_dir(directory);
        }
        Some(command)
    }

    /// Reads a workspace's branch in the background.
    pub(super) fn refresh_git(&self, index: usize) -> Task<Message> {
        let Some(command) = self.git_command(index, status_arguments()) else { return Task::none() };
        let workspace = self.workspaces[index].record.id;
        crate::background::task(move || git::run(command).ok().and_then(|output| parse_status(&output)), move |status| {
            Message::GitStatusLoaded { workspace, status }
        })
    }

    pub(super) fn refresh_active_git(&self) -> Task<Message> {
        self.active.map_or_else(Task::none, |index| self.refresh_git(index))
    }

    pub(super) fn load_history(&self) -> Task<Message> {
        let Some(index) = self.active else { return Task::none() };
        let scope = self.workspaces[index].files.as_ref().map_or_else(Scope::default, |panel| panel.scope);
        let Some(command) = self.git_command(index, graph_arguments(scope)) else { return Task::none() };
        let workspace = self.workspaces[index].record.id;
        let read = move || git::run(command).map(|output| Arc::new(history::Graph::new(history::parse(&output, scope))));
        crate::background::task(read, move |history| Message::HistoryLoaded { workspace, history })
    }

    /// The commands that read a workspace's changes: its place in the repository, then its status.
    pub(super) fn change_commands(&self, index: usize) -> Option<(Command, Command)> {
        Some((self.git_command(index, git::prefix_arguments())?, self.git_command(index, git::changes_arguments())?))
    }

    /// Reads the uncommitted changes of the active workspace's folder in the background.
    pub(super) fn load_changes(&self) -> Task<Message> {
        let Some(index) = self.active else { return Task::none() };
        let Some((prefix, status)) = self.change_commands(index) else { return Task::none() };
        let workspace = self.workspaces[index].record.id;
        crate::background::task(move || read_changes(prefix, status), move |changes| Message::ChangesLoaded { workspace, changes })
    }

    pub(super) fn changes_loaded(&mut self, workspace: u64, changes: Result<ChangeSet, String>) -> Task<Message> {
        let active = self.active_workspace().is_some_and(|item| item.record.id == workspace);
        let item = self.workspaces.iter_mut().find(|item| item.record.id == workspace);
        let Some(panel) = item.and_then(|item| item.files.as_mut()) else { return Task::none() };
        let panel = &mut panel.changes;
        // A file that was committed or reverted meanwhile is no longer there to show.
        if let (Some(path), Ok(set)) = (&panel.selected, &changes)
            && set.find(path).is_none()
        {
            panel.selected = None;
        }
        panel.set = Some(changes);
        panel.render();
        if active { self.load_diff() } else { Task::none() }
    }

    /// Chooses a row of the changes list and reads its diff.
    pub(super) fn click_change(&mut self, row: usize) -> Task<Message> {
        let Some(panel) = self.active_panel_mut() else { return Task::none() };
        let panel = &mut panel.changes;
        let Some(Ok(set)) = &panel.set else { return Task::none() };
        let selected = match row {
            0 => None,
            row => match set.changes.get(row - 1) {
                Some(change) => Some(change.path.clone()),
                None => return Task::none(),
            },
        };
        panel.selected = selected;
        panel.render();
        self.load_diff()
    }

    /// Reads the diff of the chosen change, or of all of them, in the background.
    fn load_diff(&mut self) -> Task<Message> {
        let Some(index) = self.active else { return Task::none() };
        let Some(panel) = self.workspaces[index].files.as_mut() else { return Task::none() };
        let changes = &mut panel.changes;
        changes.request += 1;
        let request = changes.request;
        let Some(Ok(set)) = &changes.set else { return Task::none() };
        let chosen = changes.selected.as_ref().and_then(|path| set.find(path)).cloned();
        let new_files: Vec<String> = match &chosen {
            Some(change) if change.untracked() => vec![change.path.clone()],
            Some(_) => Vec::new(),
            None => set.changes.iter().filter(|change| change.untracked()).take(MAX_NEW_IN_ALL).map(|change| change.path.clone()).collect(),
        };
        // The tracked part: the chosen file with a rename's source, or the whole folder.
        let tracked: Option<Vec<String>> = match &chosen {
            Some(change) if change.untracked() => None,
            Some(change) => Some(change.from.iter().chain([&change.path]).cloned().collect()),
            None => Some(vec![".".to_owned()]),
        };
        let against = |base: &str| {
            let paths = tracked.as_ref()?;
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            self.git_command(index, git::diff_arguments(&paths, base))
        };
        let (head, empty) = (against("HEAD"), against(git::EMPTY_TREE));
        let added: Option<Vec<_>> = new_files.iter().map(|path| self.git_command(index, git::new_file_arguments(path))).collect();
        let Some(added) = added else { return Task::none() };
        let workspace = self.workspaces[index].record.id;
        let read = move || {
            let mut text = String::new();
            if let Some(head) = head {
                // A repository without a commit has no HEAD to compare with.
                let output = match git::run(head) {
                    Ok(output) => output,
                    Err(_) => empty.map_or_else(|| Err("Cannot read the changes.".to_owned()), git::run)?,
                };
                text.push_str(&output);
            }
            for command in added {
                text.push_str(&git::run_diff(command)?);
            }
            Ok(changes::diff_lines(&text))
        };
        crate::background::task(read, move |diff| Message::DiffLoaded { workspace, request, diff })
    }

    pub(super) fn diff_loaded(&mut self, workspace: u64, request: u64, diff: Result<Arc<Vec<crate::preview::Line>>, String>) {
        let item = self.workspaces.iter_mut().find(|item| item.record.id == workspace);
        let Some(panel) = item.and_then(|item| item.files.as_mut()) else { return };
        let panel = &mut panel.changes;
        if panel.request != request {
            return;
        }
        // The same diff read again keeps its lines, and with them where the view was scrolled.
        let same = matches!((&panel.diff, &diff), (Some(Ok(old)), Ok(new)) if old == new);
        if !same {
            panel.diff = Some(diff);
        }
    }

    /// Runs a git command in a tab that then stays at a prompt: the tab of the last one while
    /// its shell waits there, and a new tab otherwise.
    fn git_tab(&mut self, script: &str, arguments: &[String], env: Vec<(String, String)>) {
        if self.git_in_last_tab(script, arguments, &env) {
            return;
        }
        let shell = self.shell.as_ref().map_or_else(|| (crate::sandbox::login_shell(), Vec::new()), |shell| (shell.program.clone(), shell.args.clone()));
        let launch = Launch { program: Some(git::then_shell(script, arguments, shell)), directory: None, env };
        let id = self.next_terminal;
        self.open_terminal(launch);
        if let (Some(index), true) = (self.active, self.next_terminal > id) {
            self.workspaces[index].git_tab = Some(id);
        }
    }

    /// Types the command into the tab of the last one and shows that tab. The shell there must
    /// run nothing: a line typed into a program, such as an agent or `ssh`, is not a command.
    fn git_in_last_tab(&mut self, script: &str, arguments: &[String], env: &[(String, String)]) -> bool {
        let Some(index) = self.active else { return false };
        let workspace = &self.workspaces[index];
        let record = &workspace.record;
        let Some(id) = workspace.git_tab.filter(|_| record.ssh.is_none()) else { return false };
        let Some(position) = workspace.tabs.as_ref().and_then(|tabs| tabs.position(|tab| tab.id == id)) else { return false };
        let shell = self.shell.as_ref().map_or_else(crate::sandbox::login_shell, |shell| shell.program.clone());
        let at_prompt = workspace.tabs.as_ref().is_some_and(|tabs| tabs.iter().any(|tab| tab.id == id && tab.terminal.at_prompt(&shell)));
        if !at_prompt {
            return false;
        }
        let file = git::script_file(script, arguments, env, &record.directory);
        let Some(line) = self.script_line(id, record.isolation != Isolation::Full, &file) else { return false };
        let Some(tabs) = self.workspaces[index].tabs.as_mut() else { return false };
        tabs.select(position);
        tabs.active_mut().input(format!("{line}\r").into_bytes());
        self.sync_visibility();
        true
    }

    /// Puts a script where the terminal `id` reads it, and gives the line that runs it there.
    /// The line is typed into whatever shell the user chose, so it must mean the same in all of
    /// them: only plain characters, or no line at all.
    #[cfg(unix)]
    fn script_line(&self, id: TerminalId, sandboxed: bool, file: &str) -> Option<String> {
        let path = self.hub.terminal_folder(id).join(GIT_SCRIPT);
        std::fs::write(&path, file).ok()?;
        let seen = if sandboxed { std::path::Path::new(crate::link::SANDBOX_FOLDER).join(GIT_SCRIPT) } else { path };
        let seen = seen.to_str()?;
        let plain = seen.chars().all(|character| character.is_ascii_alphanumeric() || "/._-".contains(character));
        plain.then(|| format!("{} {seen}", git::script_shell()))
    }

    /// On Windows the line is a command of the terminal's own, next to `rustyshell-link`: the
    /// script for the shell of Git for Windows, and a `.cmd` that hands it to that shell for
    /// PowerShell and the command prompt.
    #[cfg(not(unix))]
    fn script_line(&self, id: TerminalId, _sandboxed: bool, file: &str) -> Option<String> {
        let folder = self.hub.command_folder().ok()?;
        let name = format!("rustyshell-{GIT_SCRIPT}-{id}");
        let path = folder.join(&name);
        std::fs::write(&path, file).ok()?;
        let run = format!("@\"{}\" \"{}\"\r\n", git::script_shell(), path.display());
        std::fs::write(folder.join(format!("{name}.cmd")), run).ok()?;
        Some(name)
    }

    pub(super) fn pull(&mut self) {
        self.close_forms();
        self.git_tab(git::PULL, &[], Vec::new());
    }

    /// What was pushed cannot be taken back, so the user is asked first.
    pub(super) fn ask_to_push(&mut self) {
        self.close_forms();
        self.push_question = self.active_workspace().map(|workspace| workspace.record.id);
    }

    /// Pushes the branch the user was asked about.
    pub(super) fn push(&mut self) {
        let asked = self.push_question;
        self.close_forms();
        if asked.is_none() || asked != self.active_workspace().map(|workspace| workspace.record.id) {
            return;
        }
        self.git_tab(git::PUSH, &[], Vec::new());
    }

    /// Opens the list of branches and reads them in the background.
    pub(super) fn open_branches(&mut self) -> Task<Message> {
        self.close_forms();
        let Some(index) = self.active else { return Task::none() };
        let workspace = self.workspaces[index].record.id;
        self.branch_dialog = Some(BranchDialog { workspace, branches: None, new_name: String::new(), error: None });
        let focus = operation::focus(new_branch_input_id());
        let Some(command) = self.git_command(index, git::branches_arguments()) else {
            return focus.chain(Task::done(Message::BranchesLoaded { workspace, branches: Err("Cannot read the branches.".to_owned()) }));
        };
        let read = move || git::run(command).map(|output| git::parse_branches(&output));
        Task::batch([focus, crate::background::task(read, move |branches| Message::BranchesLoaded { workspace, branches })])
    }

    /// Makes the branch named in the window at the current commit, in a tab as a switch runs.
    pub(super) fn create_branch(&mut self) {
        let Some(dialog) = &mut self.branch_dialog else { return };
        let name = dialog.new_name.trim().to_owned();
        if let Some(error) = git::branch_name_error(&name) {
            dialog.error = Some(error.to_owned());
            return;
        }
        let taken = matches!(&dialog.branches, Some(Ok(branches)) if branches.iter().any(|branch| !branch.remote && branch.name == name));
        if taken {
            dialog.error = Some("A branch of that name exists: choose it below.".to_owned());
            return;
        }
        self.close_forms();
        self.git_tab(git::CREATE_BRANCH, &[name], Vec::new());
    }

    /// Switches in a new tab of the workspace, so a refusal over uncommitted changes is seen.
    pub(super) fn switch_branch(&mut self, branch: &git::Branch) {
        self.close_forms();
        let script = if branch.remote { git::SWITCH_TRACK } else { git::SWITCH };
        self.git_tab(script, std::slice::from_ref(&branch.name), Vec::new());
    }

    pub(super) fn open_commit_dialog(&mut self) -> Task<Message> {
        self.close_forms();
        let Some(workspace) = self.active_workspace().map(|item| item.record.id) else { return Task::none() };
        // The author entered last shows at once; the user's git settings, which come before
        // it, take a `git` to read and follow a moment later.
        let name = author(None, self.git_name.as_ref());
        let email = author(None, self.git_email.as_ref());
        let global = crate::background::task(
            || (git::global_setting("user.name"), git::global_setting("user.email")),
            move |(name, email)| Message::CommitAuthorLoaded { workspace, name, email },
        );
        let read = self.active.and_then(|index| self.change_commands(index)).map_or_else(
            || Task::done(Message::CommitChangesLoaded { workspace, changes: Err("Cannot read the changes.".to_owned()) }),
            |(prefix, status)| {
                crate::background::task(move || read_changes(prefix, status), move |changes| {
                    Message::CommitChangesLoaded { workspace, changes }
                })
            },
        );
        self.commit_dialog = Some(CommitDialog {
            workspace,
            name,
            email,
            author_edited: (false, false),
            message: String::new(),
            changes: None,
            excluded: HashSet::new(),
            error: None,
        });
        Task::batch([operation::focus(commit_input_id()), read, global])
    }

    /// Fills in the author from the user's git settings, where the user has not typed one.
    pub(super) fn commit_author_loaded(&mut self, workspace: u64, name: Option<String>, email: Option<String>) {
        let Some(dialog) = self.commit_dialog.as_mut().filter(|dialog| dialog.workspace == workspace) else { return };
        if let (Some(name), false) = (name, dialog.author_edited.0) {
            dialog.name = name;
        }
        if let (Some(email), false) = (email, dialog.author_edited.1) {
            dialog.email = email;
        }
    }

    pub(super) fn submit_commit(&mut self) {
        let Some(dialog) = &mut self.commit_dialog else { return };
        let (name, email) = (dialog.name.trim().to_owned(), dialog.email.trim().to_owned());
        let message = dialog.message.trim().to_owned();
        let excluded = dialog.excluded_paths();
        let left_out = excluded.iter().map(|path| path.len() + 20).sum::<usize>();
        let problem = if name.is_empty() || email.is_empty() {
            Some("Fill in the author.")
        } else if message.is_empty() {
            Some("Write a message.")
        } else {
            match &dialog.changes {
                None => Some("Still reading the changes."),
                Some(Ok(set)) if set.total == 0 => Some("Nothing to commit."),
                Some(Ok(set)) if set.total == set.changes.len() && dialog.excluded.len() >= set.total => {
                    Some("Choose at least one file.")
                }
                _ if left_out > MAX_LEFT_OUT => Some("Too many files left out. Commit them from a terminal."),
                _ => None,
            }
        };
        if let Some(problem) = problem {
            dialog.error = Some(problem.to_owned());
            return;
        }
        let excluded: Vec<&str> = excluded.iter().map(String::as_str).collect();
        let arguments = git::commit_arguments(&message, &excluded);
        self.commit_dialog = None;
        self.git_name = Some(name.clone());
        self.git_email = Some(email.clone());
        self.save();
        self.git_tab(git::COMMIT, &arguments, git::identity(&name, &email));
    }

    /// The folder whose keys a workspace's sandbox sees.
    fn keys_folder(&self, workspace: u64) -> Option<PathBuf> {
        let record = &self.workspaces.iter().find(|item| item.record.id == workspace)?.record;
        (record.isolation != Isolation::Full)
            .then(|| keys::folder(&self.store.private_home(record.id, record.isolation)))
    }

    pub(super) fn open_keys_dialog(&mut self) {
        self.close_forms();
        let Some(workspace) = self.active_workspace().map(|item| item.record.id) else { return };
        let keys = self.keys_folder(workspace).map(|folder| keys::list(&folder)).unwrap_or_default();
        self.keys_dialog = Some(KeysDialog { workspace, keys, error: None });
    }

    fn reload_keys(&mut self, error: Option<String>) {
        let Some(dialog) = &self.keys_dialog else { return };
        let folder = self.keys_folder(dialog.workspace);
        if let Some(dialog) = &mut self.keys_dialog {
            dialog.keys = folder.map(|folder| keys::list(&folder)).unwrap_or_default();
            dialog.error = error;
        }
    }

    pub(super) fn generate_key(&mut self) {
        let Some(folder) = self.keys_dialog.as_ref().and_then(|dialog| self.keys_folder(dialog.workspace)) else {
            return;
        };
        let error = keys::generate(&folder).err();
        self.reload_keys(error);
    }

    pub(super) fn browse_key(&self) -> Task<Message> {
        let start = std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".ssh")).unwrap_or_default();
        crate::background::task(move || pick_file(&start), Message::KeyPicked)
    }

    pub(super) fn key_picked(&mut self, result: Result<Option<PathBuf>, String>) {
        let Some(folder) = self.keys_dialog.as_ref().and_then(|dialog| self.keys_folder(dialog.workspace)) else {
            return;
        };
        let error = match result {
            Ok(Some(path)) => keys::import(&folder, &path).err(),
            Ok(None) => return,
            Err(error) => Some(error),
        };
        self.reload_keys(error);
    }
}

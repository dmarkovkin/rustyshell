//! The forms that add workspaces and bookmarks, and the search in the file panel.

use std::path::PathBuf;

use iced::Task;
use iced::widget::operation;

use super::level_menu::{LevelMenu, Place};
use super::slots::List;
use super::file_panel::{Search, search_input_id};
use super::env_dialog::env_input_id;
use super::add_dialogs::{path_input_id, ssh_input_id};
use super::{App, Message, Workspace};
use crate::completion::complete;
use crate::environment::{Variable, same_name};
use crate::folder_dialog::pick_folder;
use crate::preview::search::{Match, find};
use crate::sandbox::{Isolation, check_project_folder};
use crate::ssh::SshBookmark;
use crate::ssh_config::{ConfigHost, SshConfig};
use crate::store::{WorkspaceRecord, folder_name, resolve_directory};

/// The form that adds a workspace. While it is open the keyboard belongs to it.
pub struct AddForm {
    pub path: String,
    pub error: Option<String>,
    pub isolation: Isolation,
    pub suggestions: Vec<String>,
    /// The suggestion the arrows point at, which Tab takes.
    pub selected: usize,
}

/// The line in a workspace's settings that adds a variable.
#[derive(Default)]
pub struct EnvInput {
    pub text: String,
    pub error: Option<String>,
}

/// The form that adds an SSH bookmark, or changes one.
pub struct SshForm {
    /// The bookmark it changes.
    pub editing: Option<u64>,
    /// Where to: with the user in a new bookmark, without in one that is changed.
    pub target: String,
    /// The user's name there, in a field of its own when a bookmark is changed.
    pub user: String,
    pub error: Option<String>,
    /// The private keys in `~/.ssh` and in the user's other key folders.
    pub keys: Vec<PathBuf>,
    /// The key to sign in with; without one, `ssh` decides.
    pub key: Option<PathBuf>,
    /// A folder typed to look for keys in.
    pub folder: String,
    pub folder_error: Option<String>,
    /// The hosts in the user's `~/.ssh/config` that have no bookmark yet.
    pub hosts: Vec<ConfigHost>,
}

/// Where the user's own keys live, on every system.
pub fn ssh_folder() -> Option<PathBuf> {
    home().map(|home| home.join(".ssh"))
}

/// The private keys in `~/.ssh`, then in each of `folders`, by path.
fn ssh_keys(folders: &[PathBuf]) -> Vec<PathBuf> {
    let folders = ssh_folder().into_iter().chain(folders.iter().cloned());
    folders.flat_map(|folder| crate::keys::list(&folder).into_iter().map(move |key| folder.join(key.name))).collect()
}

/// The same with the key a form has `chosen`, which may lie in none of these folders.
fn offered_keys(folders: &[PathBuf], chosen: Option<&PathBuf>) -> Vec<PathBuf> {
    let mut keys = ssh_keys(folders);
    if let Some(key) = chosen.filter(|key| !keys.contains(key)) {
        keys.push(key.clone());
    }
    keys
}

/// A key as the form names it: by its name in `~/.ssh`, by its path elsewhere.
pub fn key_label(key: &std::path::Path) -> String {
    match (key.parent(), key.file_name()) {
        (Some(parent), Some(name)) if ssh_folder().as_deref() == Some(parent) => name.to_string_lossy().into_owned(),
        // Elsewhere the folder's own name tells keys of the same name apart.
        (Some(parent), Some(name)) => match parent.file_name() {
            Some(folder) => format!("{}/{}", folder.to_string_lossy(), name.to_string_lossy()),
            None => super::sidebar::short_path(key),
        },
        _ => super::sidebar::short_path(key),
    }
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

impl AddForm {
    fn set_path(&mut self, path: String) {
        self.suggestions = complete(&path, home().as_deref()).matches;
        self.selected = 0;
        self.path = path;
        self.error = None;
    }

    /// Moves the highlight through the suggestions, wrapping at either end.
    pub fn step(&mut self, step: isize) {
        let count = self.suggestions.len();
        if count > 0 {
            self.selected = (self.selected as isize + step).rem_euclid(count as isize) as usize;
        }
    }
}

impl App {
    pub(super) fn close_forms(&mut self) {
        self.add_form = None;
        self.ssh_form = None;
        self.level_menu = None;
        self.level_change = None;
        self.push_question = None;
        self.item_menu = None;
        self.shell_menu = None;
        self.sudo_problem = None;
        self.env_dialog = None;
        self.access_dialog = None;
        self.commit_dialog = None;
        self.branch_dialog = None;
        self.keys_dialog = None;
        self.palette = None;
        self.settings = None;
        self.renaming = None;
        self.link_dialog = None;
        self.link_error = None;
        self.window.confirming_close = false;
        self.ports_dialog = None;
        if let Some(panel) = self.active_panel_mut() {
            panel.open_menu = false;
        }
        if let Some(remote) = self.active_remote_mut() {
            remote.upload_menu = false;
        }
    }

    pub(super) fn start_add_workspace(&mut self) -> Task<Message> {
        self.close_forms();
        self.add_form = Some(AddForm {
            path: String::new(),
            error: None,
            isolation: Isolation::for_new_workspace(),
            suggestions: Vec::new(),
            selected: 0,
        });
        operation::focus(path_input_id())
    }

    pub(super) fn start_add_ssh(&mut self) -> Task<Message> {
        self.close_forms();
        let keys = ssh_keys(&self.ssh_key_folders);
        let mut hosts = ssh_folder().map(|folder| SshConfig::read(&folder).hosts).unwrap_or_default();
        let known = |host: &ConfigHost| self.workspaces.iter().filter_map(|item| item.record.ssh.as_ref()).any(|bookmark| bookmark.label() == host.alias);
        hosts.retain(|host| !known(host));
        self.ssh_form = Some(SshForm { editing: None, target: String::new(), user: String::new(), error: None, keys, key: None, folder: String::new(), folder_error: None, hosts });
        operation::focus(ssh_input_id())
    }

    /// Adds a folder whose keys the SSH form offers, from now on for every new bookmark.
    pub(super) fn add_ssh_folder(&mut self, picked: Option<PathBuf>) {
        let Some(form) = &mut self.ssh_form else { return };
        let folder = match picked.map_or_else(|| resolve_directory(&form.folder), |path| resolve_directory(&path.display().to_string())) {
            Ok(folder) => folder,
            Err(error) => {
                form.folder_error = Some(error);
                return;
            }
        };
        form.folder.clear();
        form.folder_error = None;
        if ssh_folder().as_ref() == Some(&folder) || self.ssh_key_folders.contains(&folder) {
            return;
        }
        if crate::keys::list(&folder).is_empty() {
            form.folder_error = Some("No private keys in that folder.".to_owned());
            return;
        }
        self.ssh_key_folders.push(folder);
        form.keys = offered_keys(&self.ssh_key_folders, form.key.as_ref());
        self.save();
    }

    pub(super) fn remove_ssh_folder(&mut self, folder: &std::path::Path) {
        self.ssh_key_folders.retain(|item| item != folder);
        if let Some(form) = &mut self.ssh_form {
            form.key.take_if(|key| key.parent() == Some(folder));
            form.keys = offered_keys(&self.ssh_key_folders, form.key.as_ref());
        }
        self.save();
    }

    pub(super) fn browse_ssh_folder(&self) -> Task<Message> {
        let start = ssh_folder().filter(|folder| folder.is_dir()).or_else(home).unwrap_or_else(|| PathBuf::from("."));
        crate::background::task(move || pick_folder(&start), Message::SshFolderPicked)
    }

    pub(super) fn ssh_folder_picked(&mut self, result: Result<Option<PathBuf>, String>) {
        match result {
            Ok(Some(path)) => self.add_ssh_folder(Some(path)),
            Ok(None) => {}
            Err(error) => {
                if let Some(form) = &mut self.ssh_form {
                    form.folder_error = Some(error);
                }
            }
        }
    }

    /// Opens or closes the menu of levels at the shield that was pressed.
    pub(super) fn toggle_level_menu(&mut self, workspace: u64, place: Place) {
        let menu = Some(LevelMenu { workspace, place });
        let open = self.level_menu == menu;
        self.close_forms();
        self.level_menu = menu.filter(|_| !open);
    }

    /// Opens the active workspace's environment.
    pub(super) fn open_env_dialog(&mut self) -> Task<Message> {
        self.close_forms();
        self.env_input = EnvInput::default();
        self.env_dialog = self.active_workspace().map(|workspace| workspace.record.id);
        operation::focus(env_input_id())
    }

    /// Adds a variable, replacing one of the same name. Running terminals keep what they have.
    pub(super) fn add_variable(&mut self) {
        let Some(id) = self.env_dialog else { return };
        let variable = match Variable::parse(&self.env_input.text) {
            Ok(variable) => variable,
            Err(error) => {
                self.env_input.error = Some(error);
                return;
            }
        };
        let Some(workspace) = self.workspaces.iter_mut().find(|item| item.record.id == id) else { return };
        let variables = &mut workspace.record.env;
        variables.retain(|existing| !same_name(&existing.name, &variable.name));
        variables.push(variable);
        self.env_input = EnvInput::default();
        self.save();
    }

    pub(super) fn remove_variable(&mut self, workspace: u64, name: &str) {
        if let Some(item) = self.workspaces.iter_mut().find(|item| item.record.id == workspace) {
            item.record.env.retain(|variable| variable.name != name);
            self.save();
        }
    }

    pub(super) fn path_changed(&mut self, path: String) {
        if let Some(form) = &mut self.add_form {
            form.set_path(path);
        }
    }

    /// Tab: takes the highlighted suggestion, the top one unless the arrows moved it. Without
    /// suggestions it extends the path as far as the folders on disk agree.
    pub(super) fn complete_path(&mut self) -> Task<Message> {
        let Some(form) = &mut self.add_form else { return Task::none() };
        let path = match form.suggestions.get(form.selected) {
            Some(suggestion) => suggestion.clone(),
            None => complete(&form.path, home().as_deref()).common,
        };
        form.set_path(path);
        operation::move_cursor_to_end(path_input_id())
    }

    /// The arrows: through the commands in the library, or through the suggested folders.
    pub(super) fn step_selection(&mut self, step: isize) -> Task<Message> {
        if self.palette.is_some() {
            return self.command_message(super::commands::CommandMessage::Step(step));
        }
        if let Some(form) = &mut self.add_form {
            form.step(step);
        }
        Task::none()
    }

    pub(super) fn pick_suggestion(&mut self, path: String) -> Task<Message> {
        self.path_changed(path);
        operation::focus(path_input_id()).chain(operation::move_cursor_to_end(path_input_id()))
    }

    pub(super) fn browse_folder(&self) -> Task<Message> {
        let start = self
            .add_form
            .as_ref()
            .and_then(|form| resolve_directory(&form.path).ok())
            .or_else(home)
            .unwrap_or_else(|| PathBuf::from("."));
        crate::background::task(move || pick_folder(&start), Message::FolderPicked)
    }

    pub(super) fn folder_picked(&mut self, result: Result<Option<PathBuf>, String>) {
        let Some(form) = &mut self.add_form else { return };
        match result {
            Ok(Some(path)) => form.set_path(path.display().to_string()),
            Ok(None) => {}
            Err(error) => form.error = Some(error),
        }
    }

    pub(super) fn submit_workspace(&mut self) {
        let Some(form) = &mut self.add_form else { return };
        let directory = match resolve_directory(&form.path) {
            Ok(directory) => directory,
            Err(error) => {
                form.error = Some(error);
                return;
            }
        };
        let isolation = form.isolation;
        if isolation != Isolation::Full
            && let Some(home) = home()
            && let Err(error) = check_project_folder(&directory, &home, &self.store.protected())
        {
            form.error = Some(format!("{error} Choose Full or another folder."));
            return;
        }
        self.add_form = None;
        let name = folder_name(&directory);
        self.add_workspace(name, directory, isolation, None);
    }

    /// Opens the form with what a bookmark has.
    pub(super) fn edit_ssh(&mut self, id: u64) -> Task<Message> {
        self.close_forms();
        let Some(bookmark) = self.workspaces.iter().find(|item| item.record.id == id).and_then(|item| item.record.ssh.as_ref()) else { return Task::none() };
        let label = bookmark.label();
        let (user, address) = label.rsplit_once('@').unwrap_or(("", &label));
        self.ssh_form = Some(SshForm {
            editing: Some(id),
            target: address.to_owned(),
            user: user.to_owned(),
            error: None,
            keys: offered_keys(&self.ssh_key_folders, bookmark.key.as_ref()),
            key: bookmark.key.clone(),
            folder: String::new(),
            folder_error: None,
            hosts: Vec::new(),
        });
        operation::focus(ssh_input_id()).chain(operation::move_cursor_to_end(ssh_input_id()))
    }

    /// Gives a bookmark what the form says. Its open terminals stay where they are.
    fn change_ssh(&mut self, id: u64, changed: SshBookmark) {
        let Some(workspace) = self.workspaces.iter_mut().find(|item| item.record.id == id) else { return };
        let Some(bookmark) = &mut workspace.record.ssh else { return };
        let changed = SshBookmark { forwards: bookmark.forwards.clone(), ..changed };
        if *bookmark == changed {
            return;
        }
        // A name the user gave stays.
        if workspace.record.name == bookmark.label() {
            workspace.record.name = changed.label();
        }
        if (&bookmark.destination, bookmark.port) != (&changed.destination, changed.port) {
            // The file panel must not go to the old server over a terminal that is still there.
            workspace.tabs.iter_mut().flat_map(|tabs| tabs.iter_mut()).for_each(|tab| tab.socket = None);
        }
        *bookmark = changed;
        workspace.error = None;
        if let Some(remote) = &mut workspace.remote {
            remote.start_anew();
        }
        self.save();
        if let Some(index) = self.active.filter(|index| self.workspaces[*index].record.id == id && self.shows_panel(&self.workspaces[*index])) {
            self.read_again(index);
        }
    }

    pub(super) fn ssh_target_changed(&mut self, target: String) {
        let Some(form) = &mut self.ssh_form else { return };
        form.error = None;
        // A whole address may be pasted where the user has a field of their own.
        match target.rsplit_once('@').filter(|_| form.editing.is_some()) {
            Some((user, address)) => (form.user, form.target) = (user.trim().to_owned(), address.to_owned()),
            None => form.target = target,
        }
    }

    pub(super) fn submit_ssh(&mut self) {
        let Some(form) = &mut self.ssh_form else { return };
        let target = match form.user.trim() {
            "" => form.target.trim().to_owned(),
            user => format!("{user}@{}", form.target.trim()),
        };
        let bookmark = match SshBookmark::parse(&target) {
            _ if form.target.trim().is_empty() => Err("Type the address of the server.".to_owned()),
            parsed => parsed,
        };
        let bookmark = match bookmark {
            Ok(bookmark) => {
                SshBookmark { key: form.key.clone(), ..bookmark }
            }
            Err(error) => {
                form.error = Some(error);
                return;
            }
        };
        let editing = form.editing;
        self.ssh_form = None;
        if let Some(id) = editing {
            return self.change_ssh(id, bookmark);
        }
        let directory = home().unwrap_or_else(|| PathBuf::from("."));
        // The system's ssh needs the real keys and known hosts, so bookmarks run unsandboxed.
        self.add_workspace(bookmark.label(), directory, Isolation::Full, Some(bookmark));
    }

    fn add_workspace(&mut self, name: String, directory: PathBuf, isolation: Isolation, ssh: Option<SshBookmark>) {
        let id = self.next_workspace;
        self.next_workspace += 1;
        let slot = super::slots::next_slot(&self.workspaces, if ssh.is_some() { List::Bookmarks } else { List::Folders });
        let record = WorkspaceRecord { id, name, directory, isolation, ssh, slot, ..Default::default() };
        self.workspaces.push(Workspace { record, tabs: None, files: None, error: None, git: None, git_tab: None, remote: None });
        self.arrange();
        super::slots::color(&mut self.workspaces);
        if let Some(index) = self.workspaces.iter().position(|workspace| workspace.record.id == id) {
            self.select_workspace(index);
        }
    }

    pub(super) fn active_panel_mut(&mut self) -> Option<&mut super::FilePanel> {
        self.workspaces.get_mut(self.active?)?.files.as_mut()
    }

    pub(super) fn toggle_search(&mut self) -> Task<Message> {
        if !self.active_workspace().is_some_and(|workspace| self.shows_panel(workspace)) {
            return Task::none();
        }
        let Some(panel) = self.active_viewer_mut() else { return Task::none() };
        if panel.search.take().is_some() || !panel.searchable() {
            return Task::none();
        }
        panel.search = Some(Search::default());
        operation::focus(search_input_id())
    }

    /// Closes whatever holds the keyboard, which returns it to the terminal.
    pub(super) fn release_keyboard(&mut self) {
        self.close_forms();
        if let Some(panel) = self.active_viewer_mut() {
            panel.search = None;
        }
        if let Some(remote) = self.active_remote_mut() {
            remote.path = None;
            remote.upload_menu = false;
        }
    }

    /// Searches a loaded file at once, and a large one on another thread, as it may take seconds.
    pub(super) fn search_changed(&mut self, query: String) -> Task<Message> {
        let Some(workspace) = self.active_workspace().map(|item| item.record.id) else { return Task::none() };
        let Some(panel) = self.active_viewer_mut().filter(|panel| panel.search.is_some()) else { return Task::none() };
        let matches = panel.text_lines().map(|lines| find(lines, &query)).unwrap_or_default();
        let large = panel.large_file().cloned();
        let Some(search) = &mut panel.search else { return Task::none() };
        let step = search.step + 1;
        *search = Search { query: query.clone(), matches, current: 0, step, pending: large.is_some() };
        let Some(file) = large else { return Task::none() };
        let generation = file.begin_search();
        let find = move || file.search(&query, generation).map_err(|error| error.to_string());
        crate::background::task(find, move |result| Message::LargeSearchDone { workspace, step, result })
    }

    /// Takes a large file's results, unless a newer query replaced them.
    pub(super) fn large_search_done(&mut self, workspace: u64, step: u64, result: Result<Option<Vec<Match>>, String>) {
        let item = self.workspaces.iter_mut().find(|item| item.record.id == workspace);
        let Some(search) = item.and_then(Workspace::viewer_mut).and_then(|panel| panel.search.as_mut()) else { return };
        if search.step != step {
            return;
        }
        match result {
            Ok(Some(matches)) => {
                search.matches = matches;
                search.pending = false;
                search.step += 1;
            }
            // A newer search is on its way.
            Ok(None) => {}
            Err(_) => search.pending = false,
        }
    }

    pub(super) fn step_search(&mut self, forward: bool) {
        let Some(search) = self.active_viewer_mut().and_then(|panel| panel.search.as_mut()) else { return };
        let count = search.matches.len();
        if count > 0 {
            search.current = (search.current + if forward { 1 } else { count - 1 }) % count;
            search.step += 1;
        }
    }
}

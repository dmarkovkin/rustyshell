//! The file panel of a bookmark: the server's files, and copying them there and back.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use iced::Task;
use iced::widget::{Id, operation};

use super::file_panel::Viewer;
use super::{App, Message, Workspace};
use crate::background::task;
use crate::folder_dialog::{downloads, pick_files, pick_folder};
use crate::preview::load::{Content, REMOTE_LIMIT, show};
use crate::sftp::channel::{Channel, Opener, Ways};
use crate::sftp::process::needs_key;
use crate::sftp::transfer::{self, Outcome, Plan, Progress, Request};
use crate::sftp::tree::{Click, RemoteTree};
use crate::sftp::{Error, Listing, RemotePath, Session};
use crate::ssh_agent::{self, Offer};

/// Folders as they were read, or why they were not.
type Listed = Vec<(RemotePath, Result<Listing, String>)>;

/// Why the folder asked for does not show, and what may help.
#[derive(Debug, Clone)]
pub struct Problem {
    pub words: String,
    pub offer: Option<Offer>,
}

#[derive(Debug, Clone)]
pub enum RemoteMessage {
    /// Reads what is shown again, or signs in again after that failed.
    Refresh,
    /// Closes the panel's session with the server until the user connects again.
    Disconnect,
    /// Opens a new session, in place of the one there may be, and shows the same folder.
    Reconnect,
    /// The folder asked for, which the panel then shows.
    Opened { workspace: u64, request: u64, result: Result<(RemotePath, Listing), Problem> },
    /// Starts the `ssh-agent` of Windows.
    TurnOnAgent,
    AgentTurnedOn { workspace: u64, result: Result<bool, String> },
    /// Gives the agent a key, in a terminal that asks for the passphrase.
    AddKey(PathBuf),
    Listed { workspace: u64, connection: u64, listed: Listed },
    Click(usize),
    /// Shows the folder around the one shown.
    Up,
    EditPath,
    PathChanged(String),
    SubmitPath,
    Download,
    DownloadTo { workspace: u64, from: RemotePath, picked: Result<Option<PathBuf>, String> },
    /// Shows or hides what there is to choose for an upload.
    ToggleUpload,
    ChooseFiles,
    ChooseFolder,
    UploadPicked { workspace: u64, to: RemotePath, picked: Result<Vec<PathBuf>, String> },
    Planned { workspace: u64, transfer: u64, result: Result<Arc<Plan>, Error> },
    /// The user's answer about the files that are there already.
    Answer { replace: bool },
    Cancel,
    Finished { workspace: u64, transfer: u64, result: Result<Outcome, Error> },
    /// Takes the words about the last transfer away.
    Dismiss,
}

pub enum Stage {
    Waiting,
    /// Looks at what there is to copy.
    Looking,
    /// Files are there already, and the user is asked about them.
    Asking(Arc<Plan>),
    Copying { total: u64, since: Instant },
}

pub struct Transfer {
    id: u64,
    pub request: Request,
    pub stage: Stage,
    pub progress: Arc<Progress>,
}

impl Transfer {
    pub fn stopping(&self) -> bool {
        self.progress.cancel.load(Ordering::Relaxed)
    }
}

/// How the panel stands with its server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Link {
    /// Signs in, or will once the panel opens.
    #[default]
    Connecting,
    Up,
    /// The server could not be reached or did not let the panel in.
    Failed,
    /// The user disconnected, and nothing connects again unasked.
    Down,
}

#[derive(Default)]
pub struct RemotePanel {
    /// Each bookmark's panel opens by itself, as it signs in to a server.
    pub open: bool,
    pub link: Link,
    pub tree: RemoteTree,
    pub viewer: Viewer,
    /// The path being typed.
    pub path: Option<String>,
    pub upload_menu: bool,
    /// Why the folder asked for last does not show.
    pub problem: Option<String>,
    /// The keys that `ssh-agent` could hold for the panel, when the server did not let it in.
    pub offer: Option<Offer>,
    /// Windows is asked to turn the agent on.
    pub turning_on: bool,
    /// One at a time, in the order they were asked for.
    pub transfers: VecDeque<Transfer>,
    pub outcome: Option<Outcome>,
    /// Identifies the newest folder asked for.
    request: u64,
    /// Counts the connections, so nothing an earlier one was asked for shows.
    connection: u64,
    next_transfer: u64,
    /// Where the last download went.
    downloads: Option<PathBuf>,
    /// Looking at files goes on while others are copied.
    browsing: Arc<Channel>,
    copying: Arc<Channel>,
    /// The server lets the panel in only over a terminal's connection.
    refused: Arc<AtomicBool>,
    /// Ends the reading of a file nobody looks at any more.
    reading: Arc<AtomicBool>,
    /// The program that takes the place of `ssh` in tests.
    #[cfg(test)]
    pub server: Option<PathBuf>,
}

impl Drop for RemotePanel {
    fn drop(&mut self) {
        self.reading.store(true, Ordering::Release);
        for transfer in &self.transfers {
            transfer.progress.cancel.store(true, Ordering::Release);
        }
        self.browsing.end(false);
        self.copying.end(true);
    }
}

pub fn path_input_id() -> Id {
    Id::new("remote-path")
}

/// A typed path: from the root, from the home folder, or from the folder shown.
fn typed_path(typed: &str, shown: Option<&RemotePath>) -> RemotePath {
    let typed = typed.trim();
    match (typed.strip_prefix("~/"), shown) {
        _ if typed.is_empty() || typed == "~" => RemotePath::new("."),
        // The server starts in the home folder.
        (Some(rest), _) => RemotePath::new(format!("./{rest}")),
        (None, Some(shown)) if !typed.starts_with('/') => shown.join(typed.as_bytes()),
        _ => RemotePath::new(typed),
    }
}

/// `12 KB`, or with one digit more below ten: `1.2 GB`.
pub fn size_words(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64 / 1024.0;
    let mut unit = 0;
    while size >= 1023.5 && unit + 1 < UNITS.len() {
        size /= 1024.0;
        unit += 1;
    }
    if size < 9.95 { format!("{size:.1} {}", UNITS[unit]) } else { format!("{size:.0} {}", UNITS[unit]) }
}

impl Workspace {
    /// The open file of its panel, whichever it has.
    pub(super) fn viewer(&self) -> Option<&Viewer> {
        match &self.remote {
            Some(remote) => Some(&remote.viewer),
            None => self.files.as_ref().map(|panel| &panel.viewer),
        }
    }

    pub(super) fn viewer_mut(&mut self) -> Option<&mut Viewer> {
        match &mut self.remote {
            Some(remote) => Some(&mut remote.viewer),
            None => self.files.as_mut().map(|panel| &mut panel.viewer),
        }
    }

    /// What opens a session with its server: a connection of its own, or else that of one of its
    /// terminals, the shown one first.
    fn opener(&self) -> Option<Opener> {
        let bookmark = self.record.ssh.clone()?;
        let refused = self.remote.as_ref()?.refused.clone();
        #[cfg(test)]
        if let Some(server) = self.remote.as_ref().and_then(|remote| remote.server.clone()) {
            return Some(Opener::new(move || Ways { own: crate::background::command(&server), shared: None }, refused));
        }
        let sockets: Vec<PathBuf> = self
            .tabs
            .iter()
            .flat_map(|tabs| std::iter::once(tabs.active()).chain(tabs.iter()))
            .filter(|tab| tab.failed.is_none())
            .filter_map(|tab| tab.socket.clone())
            .collect();
        let ways = move || -> Ways { bookmark.files(&sockets) };
        Some(Opener::new(ways, refused))
    }
}

impl App {
    /// Whether the panel stands beside a workspace's terminal. A bookmark's opens by itself: it
    /// signs in to a server, which choosing the bookmark must not do unasked.
    pub(super) fn shows_panel(&self, workspace: &Workspace) -> bool {
        match (&workspace.record.ssh, &workspace.remote) {
            (None, _) => self.files_open,
            (Some(_), remote) => remote.as_ref().is_some_and(|remote| remote.open),
        }
    }

    pub(super) fn active_viewer_mut(&mut self) -> Option<&mut Viewer> {
        self.workspaces.get_mut(self.active?)?.viewer_mut()
    }

    pub(super) fn active_remote_mut(&mut self) -> Option<&mut RemotePanel> {
        self.workspaces.get_mut(self.active?)?.remote.as_mut()
    }

    /// The panel of a bookmark by its number, for what arrives later.
    fn remote_of(&mut self, workspace: u64) -> Option<(usize, &mut RemotePanel)> {
        let index = self.workspaces.iter().position(|item| item.record.id == workspace)?;
        Some((index, self.workspaces[index].remote.as_mut()?))
    }

    /// Whether files are being copied to or from any server. One that waits for an answer is not.
    pub(super) fn copying(&self) -> bool {
        self.workspaces.iter().filter_map(|workspace| workspace.remote.as_ref()).any(|remote| remote.transfers.front().is_some_and(|front| !matches!(front.stage, Stage::Asking(_))))
    }

    pub(super) fn toggle_remote(&mut self, index: usize) {
        let remote = self.workspaces[index].remote.get_or_insert_default();
        remote.open = !remote.open;
        remote.path = None;
        if remote.open {
            self.read_again(index);
        }
    }

    pub(super) fn remote_message(&mut self, message: RemoteMessage) -> Task<Message> {
        match message {
            RemoteMessage::Opened { workspace, request, result } => {
                let Some((_, remote)) = self.remote_of(workspace) else { return Task::none() };
                if remote.request != request {
                    return Task::none();
                }
                let connecting = remote.link != Link::Up;
                match result {
                    Ok((root, listing)) => {
                        remote.path = None;
                        remote.link = Link::Up;
                        remote.tree.show(root.clone());
                        remote.tree.listed(root, Ok(listing));
                        if let Some((index, _)) = self.remote_of(workspace).filter(|_| connecting) {
                            self.show_as_before(index);
                        }
                    }
                    Err(problem) => {
                        if connecting {
                            remote.link = Link::Failed;
                        }
                        remote.problem = Some(problem.words);
                        remote.offer = problem.offer;
                    }
                }
            }
            RemoteMessage::AgentTurnedOn { workspace, result } => {
                let Some((index, remote)) = self.remote_of(workspace) else { return Task::none() };
                remote.turning_on = false;
                match result {
                    // It may hold the key from before.
                    Ok(true) => self.read_again(index),
                    Ok(false) => {}
                    Err(error) => remote.problem = Some(error),
                }
            }
            RemoteMessage::Listed { workspace, connection, listed } => {
                if let Some((_, remote)) = self.remote_of(workspace).filter(|(_, remote)| remote.connection == connection) {
                    for (folder, result) in listed {
                        remote.tree.listed(folder, result);
                    }
                }
            }
            RemoteMessage::DownloadTo { workspace, from, picked } => match picked {
                Ok(Some(to)) => {
                    if let Some((_, remote)) = self.remote_of(workspace) {
                        remote.downloads = Some(to.clone());
                    }
                    self.copy(workspace, Request::Download { from, to });
                }
                Ok(None) => {}
                Err(error) => self.notice = Some(error),
            },
            RemoteMessage::UploadPicked { workspace, to, picked } => match picked {
                Ok(from) if from.is_empty() => {}
                Ok(from) => self.copy(workspace, Request::Upload { from, to }),
                Err(error) => self.notice = Some(error),
            },
            RemoteMessage::Planned { workspace, transfer, result } => self.planned(workspace, transfer, result),
            RemoteMessage::Finished { workspace, transfer, result } => self.finished(workspace, transfer, result),
            message => return self.act_on_remote(message),
        }
        Task::none()
    }

    /// What the user does in the panel on screen.
    fn act_on_remote(&mut self, message: RemoteMessage) -> Task<Message> {
        let Some(index) = self.active else { return Task::none() };
        let workspace = self.workspaces[index].record.id;
        let Some(remote) = self.workspaces[index].remote.as_mut() else { return Task::none() };
        match message {
            RemoteMessage::Refresh => self.read_again(index),
            RemoteMessage::Disconnect => remote.disconnect(),
            RemoteMessage::Reconnect => {
                remote.disconnect();
                self.connect(index);
            }
            RemoteMessage::TurnOnAgent => {
                if !std::mem::replace(&mut remote.turning_on, true) {
                    return task(ssh_agent::turn_on, move |result| Message::Remote(RemoteMessage::AgentTurnedOn { workspace, result }));
                }
            }
            RemoteMessage::AddKey(key) => self.add_key(index, &key),
            RemoteMessage::Click(row) => {
                remote.upload_menu = false;
                match remote.tree.click(row) {
                    Click::Read(folder) => self.read_folders(index, vec![folder]),
                    Click::Show { path, size } => self.show_file(index, path, size),
                    Click::Nothing => {}
                }
            }
            RemoteMessage::Up => {
                if let Some(parent) = remote.tree.root().and_then(RemotePath::parent) {
                    self.open_folder(index, parent);
                }
            }
            RemoteMessage::EditPath => {
                remote.upload_menu = false;
                remote.path = remote.tree.root().map(ToString::to_string);
                return operation::focus(path_input_id()).chain(operation::select_all(path_input_id()));
            }
            RemoteMessage::PathChanged(path) => remote.path = Some(path),
            RemoteMessage::SubmitPath => {
                if let Some(path) = &remote.path {
                    let path = typed_path(path, remote.tree.root());
                    self.open_folder(index, path);
                }
            }
            RemoteMessage::Download => {
                let Some((from, _)) = remote.tree.chosen() else { return Task::none() };
                let (from, start) = (from.clone(), remote.downloads.clone());
                let pick = move || pick_folder(&start.filter(|folder| folder.is_dir()).unwrap_or_else(downloads));
                return task(pick, move |picked| Message::Remote(RemoteMessage::DownloadTo { workspace, from, picked }));
            }
            RemoteMessage::ToggleUpload => remote.upload_menu = !remote.upload_menu,
            RemoteMessage::ChooseFiles | RemoteMessage::ChooseFolder => {
                remote.upload_menu = false;
                let Some(to) = remote.tree.target() else { return Task::none() };
                let folder = matches!(message, RemoteMessage::ChooseFolder);
                let pick = move || {
                    let start = downloads();
                    let start = start.parent().unwrap_or(&start);
                    if folder { pick_folder(start).map(|picked| picked.into_iter().collect()) } else { pick_files(start) }
                };
                return task(pick, move |picked| Message::Remote(RemoteMessage::UploadPicked { workspace, to, picked }));
            }
            RemoteMessage::Answer { replace } => {
                let Some(transfer) = remote.transfers.front() else { return Task::none() };
                let Stage::Asking(plan) = &transfer.stage else { return Task::none() };
                let plan = if replace { plan.clone() } else { Arc::new(Plan::clone(plan).without_existing()) };
                self.start_copying(index, plan);
            }
            RemoteMessage::Cancel => {
                let Some(transfer) = remote.transfers.front() else { return Task::none() };
                if matches!(transfer.stage, Stage::Asking(_) | Stage::Waiting) {
                    remote.end_transfer();
                    self.next_copy(index);
                } else if !transfer.stopping() {
                    let progress = transfer.progress.clone();
                    progress.cancel.store(true, Ordering::Release);
                    remote.copying.cut_off_later(move || progress.ended.load(Ordering::Acquire));
                }
            }
            RemoteMessage::Dismiss => remote.outcome = None,
            _ => {}
        }
        Task::none()
    }

    /// Signs in and opens the folder shown last, or the first one: the user's home.
    fn connect(&mut self, index: usize) {
        let Some(remote) = &mut self.workspaces[index].remote else { return };
        remote.link = Link::Connecting;
        // A key may let it in by now.
        remote.refused = Arc::default();
        let folder = remote.tree.root().cloned().unwrap_or_else(|| RemotePath::new("."));
        self.open_folder(index, folder);
    }

    /// Fills what a new connection shows besides its folder: the open folders in it, and the
    /// chosen file.
    fn show_as_before(&mut self, index: usize) {
        let Some(remote) = &self.workspaces[index].remote else { return };
        let inside: Vec<_> = remote.tree.open_folders().into_iter().skip(1).collect();
        let file = remote.tree.chosen().and_then(|(path, size)| Some((path.clone(), size?)));
        if !inside.is_empty() {
            self.read_folders(index, inside);
        }
        if let Some((path, size)) = file {
            self.show_file(index, path, Some(size));
        }
    }

    /// Reads the folders on screen again, or connects where that is still to be done. What the
    /// user disconnected stays so.
    pub(super) fn read_again(&mut self, index: usize) {
        let Some(remote) = &mut self.workspaces[index].remote else { return };
        match remote.link {
            Link::Down => return,
            Link::Connecting | Link::Failed => return self.connect(index),
            Link::Up => {}
        }
        remote.problem = None;
        let folders = remote.tree.open_folders();
        self.read_folders(index, folders);
    }

    fn open_folder(&mut self, index: usize, path: RemotePath) {
        let workspace = self.workspaces[index].record.id;
        let Some(opener) = self.workspaces[index].opener() else { return };
        let bookmark = self.workspaces[index].record.ssh.clone();
        let Some(remote) = &mut self.workspaces[index].remote else { return };
        remote.request += 1;
        remote.problem = None;
        remote.offer = None;
        let (request, channel, connecting) = (remote.request, remote.browsing.clone(), remote.link != Link::Up);
        let read = move || {
            let open = |session: &mut Session, path: &RemotePath| {
                let root = session.resolve(path)?;
                let listing = session.list(&root)?;
                Ok((root, listing))
            };
            let result = channel.with(&opener, &Arc::default(), |session| match open(session, &path) {
                // The folder shown before may be gone by now.
                Err(Error::Refused { .. }) if connecting => open(session, &RemotePath::new(".")),
                result => result,
            });
            result.map_err(|error| match error {
                Error::Refused { .. } => Problem { words: format!("{path}: {error}"), offer: None },
                error => {
                    // Elsewhere the panel can go over the terminal's connection.
                    let bookmark = bookmark.filter(|_| cfg!(windows) && needs_key(&error));
                    let offer = bookmark.zip(super::forms::home()).and_then(|(bookmark, home)| ssh_agent::offer(&bookmark, &home, |name| crate::background::command(name)));
                    // What to do about it stands in the offer.
                    let words = if offer.is_some() { "The server did not let the file panel in.".to_owned() } else { error.to_string() };
                    Problem { words, offer }
                }
            })
        };
        self.defer(task(read, move |result| Message::Remote(RemoteMessage::Opened { workspace, request, result })));
    }

    fn read_folders(&mut self, index: usize, folders: Vec<RemotePath>) {
        let workspace = self.workspaces[index].record.id;
        let Some(opener) = self.workspaces[index].opener() else { return };
        let Some(remote) = &self.workspaces[index].remote else { return };
        let (channel, connection) = (remote.browsing.clone(), remote.connection);
        let read = move || -> Listed {
            let mut lost = None;
            let list = |folder: RemotePath| {
                let result = match &lost {
                    // Each would wait as long for a server that is gone.
                    Some(error) => Err(String::clone(error)),
                    None => channel.with(&opener, &Arc::default(), |session| session.list(&folder)).map_err(|error| {
                        if error.ends_session() {
                            lost = Some(error.to_string());
                        }
                        error.to_string()
                    }),
                };
                (folder, result)
            };
            folders.into_iter().map(list).collect()
        };
        self.defer(task(read, move |listed| Message::Remote(RemoteMessage::Listed { workspace, connection, listed })));
    }

    /// Fetches a file to look at it. A large one is left to a download.
    fn show_file(&mut self, index: usize, path: RemotePath, size: Option<u64>) {
        let workspace = self.workspaces[index].record.id;
        let Some(opener) = self.workspaces[index].opener() else { return };
        let Some(remote) = &mut self.workspaces[index].remote else { return };
        let request = remote.viewer.next();
        remote.reading.store(true, Ordering::Release);
        remote.reading = Arc::default();
        let notice = |words: String| Some(Content::Notice(words));
        let size = match size {
            None => {
                remote.viewer.content = notice("Not a regular file.".to_owned());
                return;
            }
            Some(size) if size > REMOTE_LIMIT => {
                remote.viewer.content = notice(format!("{}: too large to show from the server. Download it to open it.", size_words(size)));
                return;
            }
            Some(size) => size,
        };
        remote.viewer.content = notice("Reading…".to_owned());
        let (channel, cancel) = (remote.browsing.clone(), remote.reading.clone());
        let read = move || {
            let name = String::from_utf8_lossy(path.name()).into_owned();
            match channel.with(&opener, &cancel, |session| session.read_start(&path, size, REMOTE_LIMIT as usize)) {
                Ok(bytes) => show(&name, bytes),
                Err(error) => Content::Notice(format!("Cannot read the file: {error}")),
            }
        };
        self.defer(task(read, move |content| Message::FileLoaded { workspace, request, content }));
    }

    pub(super) fn copy(&mut self, workspace: u64, request: Request) {
        let Some((index, remote)) = self.remote_of(workspace) else { return };
        // The user may have disconnected while choosing the files.
        if remote.link == Link::Down {
            remote.outcome = Some(Outcome { words: format!("Not connected: {}", request.label()), failed: true });
            return;
        }
        remote.next_transfer += 1;
        remote.outcome = None;
        let id = remote.next_transfer;
        remote.transfers.push_back(Transfer { id, request, stage: Stage::Waiting, progress: Arc::default() });
        self.next_copy(index);
    }

    /// Goes on with the transfer whose turn it is, unless it is under way.
    fn next_copy(&mut self, index: usize) {
        let workspace = self.workspaces[index].record.id;
        let Some(opener) = self.workspaces[index].opener() else { return };
        let Some(remote) = &mut self.workspaces[index].remote else { return };
        let Some(front) = remote.transfers.front_mut().filter(|front| matches!(front.stage, Stage::Waiting)) else { return };
        front.stage = Stage::Looking;
        let (id, request, cancel, channel) = (front.id, front.request.clone(), front.progress.cancel.clone(), remote.copying.clone());
        let look = move || channel.with(&opener, &cancel, |session| transfer::plan(session, &request, &cancel)).map(Arc::new);
        self.defer(task(look, move |result| Message::Remote(RemoteMessage::Planned { workspace, transfer: id, result })));
    }

    fn planned(&mut self, workspace: u64, id: u64, result: Result<Arc<Plan>, Error>) {
        let Some((index, remote)) = self.remote_of(workspace) else { return };
        let Some(front) = remote.transfers.front_mut().filter(|front| front.id == id) else { return };
        match result {
            Err(error) => self.finished(workspace, id, Err(error)),
            Ok(_) if front.stopping() => self.finished(workspace, id, Err(Error::Cancelled)),
            Ok(plan) if plan.existing() > 0 => front.stage = Stage::Asking(plan),
            Ok(plan) => self.start_copying(index, plan),
        }
    }

    fn start_copying(&mut self, index: usize, plan: Arc<Plan>) {
        let workspace = self.workspaces[index].record.id;
        let Some(opener) = self.workspaces[index].opener() else { return };
        let Some(remote) = &mut self.workspaces[index].remote else { return };
        let Some(front) = remote.transfers.front_mut() else { return };
        front.stage = Stage::Copying { total: plan.total(), since: Instant::now() };
        let (id, progress, channel) = (front.id, front.progress.clone(), remote.copying.clone());
        let copy = move || channel.once(&opener, &progress.cancel, |session| transfer::run(session, &plan, &progress));
        self.defer(task(copy, move |result| Message::Remote(RemoteMessage::Finished { workspace, transfer: id, result })));
    }

    fn finished(&mut self, workspace: u64, id: u64, result: Result<Outcome, Error>) {
        let Some((index, remote)) = self.remote_of(workspace) else { return };
        if remote.transfers.front().is_none_or(|front| front.id != id) {
            return;
        }
        let label = remote.transfers.front().map(|front| front.request.label()).unwrap_or_default();
        let ended = remote.end_transfer();
        remote.outcome = Some(match result {
            Ok(outcome) => outcome,
            Err(Error::Cancelled) => Outcome { words: format!("Cancelled: {label}"), failed: false },
            Err(error) => Outcome { words: format!("{label}: {error}"), failed: true },
        });
        // What was uploaded shows, also what came before a failure.
        if let Some(Request::Upload { to, .. }) = ended {
            let shown: Vec<RemotePath> = remote.tree.open_folders().into_iter().filter(|folder| *folder == to || folder.as_bytes().starts_with(to.join(b"").as_bytes())).collect();
            if !shown.is_empty() {
                self.read_folders(index, shown);
            }
        }
        self.next_copy(index);
    }
}

impl RemotePanel {
    /// Makes it the panel of another server. What it copied ends.
    pub(super) fn start_anew(&mut self) {
        let old = std::mem::take(self);
        self.open = old.open;
        self.downloads.clone_from(&old.downloads);
        // Answers to what the old one asked must not be taken for answers of the new server.
        self.request = old.request + 1;
        self.connection = old.connection + 1;
        if old.link == Link::Down {
            self.link = Link::Down;
        }
        self.next_transfer = old.next_transfer;
        self.viewer.request = old.viewer.request;
        #[cfg(test)]
        self.server.clone_from(&old.server);
    }

    /// Closes the sessions with the server and ends what they do. The folder shown is kept for
    /// the next connection.
    fn disconnect(&mut self) {
        self.link = Link::Down;
        self.request += 1;
        self.connection += 1;
        self.reading.store(true, Ordering::Release);
        for transfer in &self.transfers {
            transfer.progress.cancel.store(true, Ordering::Release);
        }
        std::mem::take(&mut self.browsing).end(false);
        // An upload takes its unfinished file away first.
        std::mem::take(&mut self.copying).end(true);
        if let Some(front) = self.transfers.front() {
            let more = self.transfers.len() - 1;
            let others = if more > 0 { format!(" (and {more} more)") } else { String::new() };
            self.outcome = Some(Outcome { words: format!("Cancelled: {}{others}", front.request.label()), failed: false });
            self.transfers.clear();
        }
        // Nothing of it may keep the keyboard while it is out of sight.
        self.viewer.next();
        self.viewer.content = None;
        self.path = None;
        self.upload_menu = false;
        self.problem = None;
        self.offer = None;
    }

    /// Takes the front transfer away.
    fn end_transfer(&mut self) -> Option<Request> {
        let front = self.transfers.pop_front()?;
        front.progress.ended.store(true, Ordering::Release);
        Some(front.request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_path_starts_where_one_expects() {
        let shown = RemotePath::new("/srv");
        let path = |typed: &str| typed_path(typed, Some(&shown)).to_string();
        assert_eq!(path("/etc"), "/etc");
        assert_eq!(path("www/a"), "/srv/www/a");
        assert_eq!(path("~"), ".");
        assert_eq!(path("~/x"), "./x");
        assert_eq!(path("  "), ".");
        assert_eq!(typed_path("etc", None).to_string(), "etc");
    }

    #[test]
    fn sizes_are_short() {
        for (bytes, words) in [(0, "0 B"), (1023, "1023 B"), (1024, "1.0 KB"), (10 * 1024, "10 KB"), (1024 * 1024 - 1, "1.0 MB"), (1_288_490_189, "1.2 GB")] {
            assert_eq!(size_words(bytes), words);
        }
    }
}

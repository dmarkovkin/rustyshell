//! Saved workspaces and settings. Holds folder paths only, never terminal output.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::environment::Variable;
use crate::library::SavedCommand;
use crate::look::{LookColors, Theme};
use crate::sandbox::{Access, Isolation};
use crate::shells::ShellCommand;
use crate::terminal::palette::ColorScheme;
use crate::tile::Hue;
use crate::ssh::SshBookmark;

const FILE_NAME: &str = "state.json";
const APP_DIRECTORY: &str = "rustyshell";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub id: u64,
    pub name: String,
    pub directory: PathBuf,
    #[serde(default)]
    pub isolation: Isolation,
    /// Makes this an SSH bookmark, whose terminals connect rather than open a shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<SshBookmark>,
    /// Variables for this workspace's terminals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<Variable>,
    /// What its sandbox may reach besides the project.
    #[serde(default, skip_serializing_if = "Access::is_empty")]
    pub access: Access,
    /// Its place in its list in the sidebar. Slots between workspaces may stay empty.
    #[serde(default)]
    pub slot: u32,
    /// Its terminals are hidden in the sidebar.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// The group it is listed in. Bookmarks have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u64>,
    /// The color of its tile, given to it once and kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue: Option<Hue>,
    /// The letters the user put on its tile in place of those of its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub letters: Option<String>,
    /// When it was last on screen or had a terminal, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened: Option<i64>,
}

/// A named group of workspaces in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceGroup {
    pub id: u64,
    pub name: String,
    /// Its workspaces are hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedState {
    pub font_size: f32,
    /// A font family name. Without one, the system monospace font is used.
    pub font_family: Option<String>,
    pub active_workspace: Option<u64>,
    /// Identifiers are never reused, as an offline workspace owns a private home.
    pub next_workspace: u64,
    /// Paths shared read-only with every sandbox, such as an agent's installation.
    pub sandbox_read_only: Vec<PathBuf>,
    /// Folders besides `~/.ssh` whose private keys the SSH form offers.
    pub ssh_key_folders: Vec<PathBuf>,
    /// The programs, such as editors, that the file panel opens folders in.
    pub folder_programs: Vec<crate::opener::FolderProgram>,
    /// The author of commits made from the git view.
    pub git_name: Option<String>,
    pub git_email: Option<String>,
    /// The command library, shared by every workspace.
    pub commands: Vec<SavedCommand>,
    /// The shell new tabs start with. Without one, the system's default.
    pub shell: Option<ShellCommand>,
    /// The look of the window.
    pub theme: Theme,
    /// The backgrounds and text colors the user set over those of each look.
    pub own_colors: LookColors,
    /// The base colors of terminals.
    pub colors: ColorScheme,
    /// The widths the user dragged the sidebar and the file panel to.
    pub sidebar_width: Option<f32>,
    pub files_width: Option<f32>,
    /// Whether Claude Code reports its usage for the sidebar, which the user turned on.
    pub claude_usage: bool,
    /// Whether the application draws the window's frame and buttons itself. Without a choice,
    /// it does on Windows and leaves it to the system elsewhere.
    pub own_frame: Option<bool>,
    /// In the order the sidebar shows them.
    pub groups: Vec<WorkspaceGroup>,
    pub workspaces: Vec<WorkspaceRecord>,
}

impl Default for SavedState {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            font_family: None,
            active_workspace: None,
            next_workspace: 1,
            sandbox_read_only: Vec::new(),
            ssh_key_folders: Vec::new(),
            folder_programs: crate::opener::FolderProgram::defaults(),
            git_name: None,
            git_email: None,
            commands: Vec::new(),
            shell: None,
            theme: Theme::default(),
            own_colors: LookColors::default(),
            colors: ColorScheme::default(),
            sidebar_width: None,
            files_width: None,
            claude_usage: false,
            own_frame: None,
            groups: Vec::new(),
            workspaces: Vec::new(),
        }
    }
}

pub struct Store {
    path: PathBuf,
    /// The folder of the sandboxes' private homes, beside `state.json` unless chosen.
    sandboxes: PathBuf,
    /// Set when the file exists but could not be read: saving would replace what is in it.
    unreadable: std::sync::atomic::AtomicBool,
    saves: Saves,
}

/// The state that waits to be written, and whether a write is under way.
#[derive(Default)]
struct Queue {
    waiting: Option<Vec<u8>>,
    writing: bool,
    /// Whether the thread that writes runs.
    started: bool,
    /// The store is gone, and its thread ends once nothing waits.
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
}

/// The saves a store has yet to write. Writing waits for the disk, so it happens away from the
/// window, and only the newest state is written when several come at once, as while zooming.
#[derive(Clone, Default)]
pub struct Saves(Arc<Shared>);

impl Saves {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.0.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until everything asked for is on disk, as before the program ends.
    pub fn flush(&self) {
        let mut queue = self.queue();
        while queue.waiting.is_some() || queue.writing {
            queue = self.0.changed.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Writes what waits, until the store is gone.
    fn write_all(&self, path: &Path) {
        let mut queue = self.queue();
        loop {
            if let Some(text) = queue.waiting.take() {
                queue.writing = true;
                drop(queue);
                if let Err(error) = write(path, &text) {
                    eprintln!("rustyshell: cannot save state: {error}");
                }
                queue = self.queue();
                queue.writing = false;
                self.0.changed.notify_all();
            } else if queue.closed {
                return;
            } else {
                queue = self.0.changed.wait(queue).unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

/// Replaces the file atomically, so a crash leaves the old or the new state.
fn write(path: &Path, text: &[u8]) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    let temporary = path.with_extension("new");
    let mut file = create_private(&temporary)?;
    file.write_all(text)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, path)
}

impl Drop for Store {
    fn drop(&mut self) {
        self.saves.flush();
        self.saves.queue().closed = true;
        self.saves.0.changed.notify_all();
    }
}

/// The per-user configuration directory, following each system's convention.
fn config_directory() -> Option<PathBuf> {
    let from = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        from("APPDATA")
    } else {
        from("XDG_CONFIG_HOME").or_else(|| Some(from("HOME")?.join(".config")))
    }
}

/// Creates the file for the new state, private from its first moment: it holds the values of
/// variables. One left by an interrupted save is replaced, and its mode set again.
#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(file)
}

/// Files under the user profile are already private on Windows.
#[cfg(not(unix))]
fn create_private(path: &Path) -> io::Result<fs::File> {
    fs::File::create(path)
}

impl Store {
    pub fn at(path: PathBuf) -> Self {
        let sandboxes = path.parent().unwrap_or(Path::new(".")).join("sandboxes");
        Self { path, sandboxes, unreadable: std::sync::atomic::AtomicBool::new(false), saves: Saves::default() }
    }

    /// Keeps the sandboxes' private homes in `folder`, apart from the settings.
    pub fn with_sandboxes(mut self, folder: PathBuf) -> Self {
        self.sandboxes = folder;
        self
    }

    /// The store in the folders the user chose with `RUSTYSHELL_DATA` and `RUSTYSHELL_SANDBOXES`,
    /// or else in the user's configuration folder.
    pub fn in_user_config() -> Result<Self, String> {
        use crate::data_folders::{DATA_VARIABLE, SANDBOXES_VARIABLE, Use, chosen};
        let directory = match chosen(DATA_VARIABLE, Use::Data)? {
            Some(folder) => folder,
            None => config_directory().ok_or("There is no folder for the settings: neither HOME nor APPDATA is set.")?.join(APP_DIRECTORY),
        };
        let store = Self::at(directory.join(FILE_NAME));
        Ok(match chosen(SANDBOXES_VARIABLE, Use::Sandboxes)? {
            Some(folder) => store.with_sandboxes(folder),
            None => store,
        })
    }

    /// The folders no sandbox may reach: the settings, with the terminals' sockets, and the
    /// private homes, each of which belongs to one sandbox alone.
    pub fn protected(&self) -> Vec<PathBuf> {
        let settings = self.folder().to_path_buf();
        if self.sandboxes.starts_with(&settings) { vec![settings] } else { vec![settings, self.sandboxes.clone()] }
    }

    /// The folder of `state.json` and of the terminals' sockets.
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }

    /// The folder that serves as the home inside a workspace's sandbox.
    ///
    /// Sandboxes with network share one, so an agent logs in once. It stays apart from the real home on purpose:
    /// files such as an agent's hooks there would run outside the sandbox. An offline workspace
    /// keeps its own, or it could pass data through the shared home to one with network access.
    pub fn private_home(&self, workspace: u64, isolation: Isolation) -> PathBuf {
        let folder = match isolation {
            Isolation::Offline => workspace.to_string(),
            Isolation::Full | Isolation::Sandbox => "shared".to_owned(),
        };
        self.sandboxes.join(folder).join("home")
    }

    /// The homes of the sandboxes that exist, each of which may hold a Claude Code's settings.
    pub fn private_homes(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(&self.sandboxes) else { return Vec::new() };
        entries.flatten().map(|entry| entry.path().join("home")).collect()
    }

    /// Reads the saved state. An unreadable file is set aside rather than overwritten.
    pub fn load(&self) -> SavedState {
        self.saves.flush();
        let text = match fs::read(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return SavedState::default(),
            Err(error) => {
                eprintln!("rustyshell: cannot read {}: {error}", self.path.display());
                self.unreadable.store(true, std::sync::atomic::Ordering::Release);
                return SavedState::default();
            }
        };
        let mut state: SavedState = serde_json::from_slice(&text).unwrap_or_else(|error| {
            eprintln!("rustyshell: damaged {}: {error}", self.path.display());
            if let Err(error) = fs::rename(&self.path, self.path.with_extension("damaged")) {
                eprintln!("rustyshell: cannot set the damaged file aside: {error}");
            }
            SavedState::default()
        });
        // Earlier versions saved Windows folders in the verbatim form.
        for workspace in &mut state.workspaces {
            workspace.directory = plain_path(std::mem::take(&mut workspace.directory));
        }
        state
    }

    /// The state as it is written. A file that could not be read is left as it is: this
    /// session started without it and would lose it.
    fn text(&self, state: &SavedState) -> io::Result<Vec<u8>> {
        if self.unreadable.load(std::sync::atomic::Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the saved state could not be read, so it is not replaced"));
        }
        Ok(serde_json::to_string_pretty(state)?.into_bytes())
    }

    /// Writes the state now and tells how it went.
    #[cfg(test)]
    pub fn save(&self, state: &SavedState) -> io::Result<()> {
        let text = self.text(state)?;
        self.saves.flush();
        write(&self.path, &text)
    }

    /// Has the state written soon, on a thread of the store's own. What goes wrong with the
    /// writing itself is reported there.
    pub fn save_later(&self, state: &SavedState) -> io::Result<()> {
        let text = self.text(state)?;
        let mut queue = self.saves.queue();
        if !queue.started {
            let (saves, path) = (self.saves.clone(), self.path.clone());
            // Without a thread the state is written here, as it always was.
            if std::thread::Builder::new().name("saves".to_owned()).spawn(move || saves.write_all(&path)).is_err() {
                drop(queue);
                return write(&self.path, &text);
            }
            queue.started = true;
        }
        queue.waiting = Some(text);
        drop(queue);
        self.saves.0.changed.notify_all();
        Ok(())
    }

    /// What is yet to be written, for whoever must wait for it after the store has moved on.
    pub fn saves(&self) -> Saves {
        self.saves.clone()
    }
}

/// Resolves what the user typed into an existing folder.
pub fn resolve_directory(input: &str) -> Result<PathBuf, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Enter a folder.".to_owned());
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let path = match (input.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home,
        (Some(rest), Some(home)) if rest.starts_with(['/', '\\']) => home.join(&rest[1..]),
        _ => PathBuf::from(input),
    };
    let resolved = plain_path(fs::canonicalize(&path).map_err(|_| "Folder not found.".to_owned())?);
    if resolved.is_dir() { Ok(resolved) } else { Err("Not a folder.".to_owned()) }
}

/// Windows resolves a path to the `\\?\C:\...` form, which shells, git and the folder dialog
/// do not take. A drive path loses that prefix; network paths keep it, as they need it.
pub fn plain_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') && rest.as_bytes()[0].is_ascii_alphabetic() => PathBuf::from(rest),
        _ => path,
    }
}

/// The last part of a path, which names a new workspace.
pub fn folder_name(directory: &Path) -> String {
    directory
        .file_name()
        .map_or_else(|| directory.display().to_string(), |name| name.to_string_lossy().into_owned())
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

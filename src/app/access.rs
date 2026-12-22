//! The window that sets what a workspace's sandbox may reach besides its project: Docker,
//! through its proxy, folders it may change, and addresses it may not reach.

use std::path::{Path, PathBuf};

use iced::Task;

use super::level_menu::Place;
use super::{App, Message};
use crate::folder_dialog::pick_folder;
use crate::network_rules::Block;
use crate::sandbox::check_writable_folder;

pub struct AccessDialog {
    pub workspace: u64,
    /// Which of the workspace's shields it was opened from.
    pub place: Place,
    pub path: String,
    /// A blocked address being typed.
    pub block: String,
    pub error: Option<String>,
    /// Where the daemon's socket is, or why there is none, as of the last look.
    pub daemon: Result<PathBuf, String>,
    /// Whether anything changed while the dialog was open; the terminals running then keep the
    /// sandbox they started with until they restart.
    pub changed: bool,
}

#[derive(Debug, Clone)]
pub enum AccessMessage {
    Open(u64),
    Docker(bool),
    Path(String),
    AddPath,
    BrowsePath,
    PathPicked(Result<Option<PathBuf>, String>),
    RemovePath(PathBuf),
    LocalNetwork(bool),
    Localhost(bool),
    Block(String),
    AddBlock,
    RemoveBlock(String),
    /// Restarts the workspace's terminals, so that they get what is set now.
    Restart,
}

fn home() -> Option<PathBuf> {
    crate::sandbox::real_home()
}

/// Checks a folder for the sandbox to change, see [`check_writable_folder`]. A folder inside or
/// around one already listed would only repeat it.
fn writable_folder(typed: &str, existing: &[PathBuf], project: &Path, settings: &[PathBuf]) -> Result<PathBuf, String> {
    let typed = typed.trim();
    let expanded = match (typed.strip_prefix("~/"), home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(typed),
    };
    if typed.is_empty() || !expanded.is_absolute() {
        return Err("Type a full path.".to_owned());
    }
    let folder = std::fs::canonicalize(&expanded).map_err(|_| "Not found.".to_owned())?;
    let home = home().ok_or("HOME is not set.")?;
    check_writable_folder(&folder, project, &home, settings)?;
    if let Some(listed) = existing.iter().find(|listed| listed.starts_with(&folder) || folder.starts_with(listed)) {
        return Err(format!("{} is listed already.", listed.display()));
    }
    Ok(folder)
}

/// Reads a destination for the sandbox not to reach. Only Windows sandboxes can keep one out.
fn blocked_address(typed: &str, existing: &[Block]) -> Result<Block, String> {
    if !cfg!(windows) {
        return Err(crate::sandbox::BLOCKS_NEED_WINDOWS.to_owned());
    }
    let block = Block::parse(typed)?;
    if existing.contains(&block) {
        return Err(format!("{block} is listed already."));
    }
    Ok(block)
}

impl App {
    pub(super) fn access_message(&mut self, message: AccessMessage) -> Task<Message> {
        if let AccessMessage::Open(workspace) = message {
            let place = self.level_menu.map_or(Place::TopBar, |menu| menu.place);
            self.close_forms();
            self.access_dialog = Some(AccessDialog { workspace, place, path: String::new(), block: String::new(), error: None, daemon: crate::docker::daemon(), changed: false });
            return Task::none();
        }
        let Some(dialog) = &mut self.access_dialog else { return Task::none() };
        dialog.error = None;
        let id = dialog.workspace;
        let Some(index) = self.workspaces.iter().position(|workspace| workspace.record.id == id) else {
            self.access_dialog = None;
            return Task::none();
        };
        let record = &mut self.workspaces[index].record;
        match message {
            AccessMessage::Open(_) => {}
            AccessMessage::Docker(on) => {
                dialog.daemon = crate::docker::daemon();
                record.access.docker = on;
            }
            AccessMessage::Path(text) => {
                dialog.path = text;
                return Task::none();
            }
            AccessMessage::AddPath => match writable_folder(&dialog.path, &record.access.writable, &record.directory, &self.store.protected()) {
                Ok(folder) => {
                    dialog.path.clear();
                    record.access.writable.push(folder);
                }
                Err(error) => {
                    dialog.error = Some(error);
                    return Task::none();
                }
            },
            AccessMessage::BrowsePath => {
                let start = home().unwrap_or_else(|| PathBuf::from("/"));
                return crate::background::task(move || pick_folder(&start), |picked| Message::Access(AccessMessage::PathPicked(picked)));
            }
            AccessMessage::PathPicked(Ok(Some(folder))) => {
                dialog.path = folder.display().to_string();
                return self.access_message(AccessMessage::AddPath);
            }
            AccessMessage::PathPicked(Ok(None)) => return Task::none(),
            AccessMessage::PathPicked(Err(error)) => {
                dialog.error = Some(error);
                return Task::none();
            }
            AccessMessage::RemovePath(folder) => record.access.writable.retain(|listed| *listed != folder),
            AccessMessage::LocalNetwork(on) => record.access.local_network = on,
            AccessMessage::Localhost(on) => record.access.localhost = on,
            AccessMessage::Block(text) => {
                dialog.block = text;
                return Task::none();
            }
            AccessMessage::AddBlock => match blocked_address(&dialog.block, &record.access.blocked) {
                Ok(block) => {
                    dialog.block.clear();
                    record.access.blocked.push(block);
                }
                Err(error) => {
                    dialog.error = Some(error);
                    return Task::none();
                }
            },
            AccessMessage::RemoveBlock(shown) => record.access.blocked.retain(|block| block.to_string() != shown),
            AccessMessage::Restart => {
                self.access_dialog = None;
                self.restart_terminals(id);
                return Task::none();
            }
        }
        dialog.changed = true;
        self.save();
        // Docker turned off, or a folder taken back, reaches running containers' next requests.
        self.refresh_docker(id);
        Task::none()
    }
}

#[cfg(test)]
#[cfg(not(windows))]
mod tests {
    use super::*;

    #[test]
    fn folders_the_sandbox_may_change_are_checked() {
        let home = home().expect("home");
        let settings = [home.join(".config").join("rustyshell")];
        let root = crate::test_folder::test_folder("access");
        let (project, data) = (root.join("project"), root.join("data"));
        std::fs::create_dir_all(&project).expect("project");
        std::fs::create_dir_all(data.join("inner")).expect("data");
        let data = std::fs::canonicalize(&data).expect("resolved");

        assert_eq!(writable_folder(&data.display().to_string(), &[], &project, &settings), Ok(data.clone()));
        assert!(writable_folder(&data.join("inner").display().to_string(), std::slice::from_ref(&data), &project, &settings).is_err());
        for refused in [home.display().to_string(), "~/.ssh".to_owned(), "~/.config".to_owned(), "/".to_owned(), "relative".to_owned()] {
            assert!(writable_folder(&refused, &[], &project, &settings).is_err(), "{refused}");
        }
        assert!(writable_folder(&project.display().to_string(), &[], &project, &settings).is_err(), "the project itself");
        assert!(writable_folder(&root.display().to_string(), &[], &project, &settings).is_err(), "a folder around the project");
    }

    #[test]
    fn only_windows_sandboxes_take_blocked_addresses() {
        assert_eq!(blocked_address("203.0.113.7", &[]), Err(crate::sandbox::BLOCKS_NEED_WINDOWS.to_owned()));
    }
}

#[cfg(test)]
#[cfg(windows)]
mod windows_tests {
    use super::*;

    #[test]
    fn blocked_addresses_are_read_once() {
        let block = blocked_address(" 10.0.0.0/8  tcp:22 ", &[]).expect("block");
        assert_eq!(block.to_string(), "10.0.0.0/8 tcp:22");
        assert!(blocked_address("10.0.0.0/8 tcp:22", std::slice::from_ref(&block)).expect_err("twice").contains("listed already"));
        assert!(blocked_address("example.com", &[]).is_err());
    }
}

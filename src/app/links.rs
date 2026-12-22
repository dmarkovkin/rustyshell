//! Linking terminals in pairs, from the chain icon on their tabs.

use std::path::PathBuf;

use super::{App, Tab};
use crate::link::{self, LinkEvent, Peer, Reach, Rights};
use crate::sandbox::{Isolation, LinkMount};
use crate::store::WorkspaceRecord;
use crate::terminal::{Launch, TerminalId};

/// How long a request to type must have been on screen before it can be allowed, so a click
/// meant for something else, or for the request before it, does not allow one nobody read.
pub(super) const APPROVAL_PAUSE: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Debug, Clone)]
pub enum LinkMessage {
    Open(TerminalId),
    /// Links the open window's terminal with another, or unlinks them.
    Toggle(TerminalId),
    Rights(Rights),
    /// The user's answer to the request to type that the window shows.
    Decide { id: u64, allow: bool },
    Event(LinkEvent),
}

fn reach(record: &WorkspaceRecord) -> Reach {
    match (record.ssh.is_some(), record.isolation) {
        (false, Isolation::Offline) => Reach::Offline,
        (false, Isolation::Sandbox) => Reach::Sandbox,
        _ => Reach::Outside,
    }
}

/// A terminal the link window offers: its tab's name and its workspace's.
pub struct Candidate {
    pub id: TerminalId,
    pub label: String,
    pub workspace: String,
    pub linked: bool,
    /// Its group's color, when it has links.
    pub color: Option<u8>,
}



impl App {
    fn peer(&self, id: TerminalId) -> Option<Peer> {
        let (workspace, tab) = self.locate(id)?;
        let item = &self.workspaces[workspace];
        let tab: &Tab = item.tabs.as_ref()?.iter().nth(tab)?;
        Some(Peer { id, label: tab.link_label().to_owned(), reach: reach(&item.record), handle: tab.terminal.handle() })
    }

    /// Every other open terminal, linked ones first.
    pub(super) fn link_candidates(&self, id: TerminalId) -> Vec<Candidate> {
        let linked: Vec<TerminalId> = self.hub.peers(id).iter().map(|peer| peer.id).collect();
        let mut candidates: Vec<Candidate> = self
            .workspaces
            .iter()
            .flat_map(|workspace| workspace.tabs.iter().flat_map(|tabs| tabs.iter()).map(move |tab| (workspace, tab)))
            .filter(|(_, tab)| tab.id != id)
            .map(|(workspace, tab)| Candidate {
                id: tab.id,
                label: tab.numbered_label(),
                workspace: workspace.record.name.clone(),
                linked: linked.contains(&tab.id),
                color: self.hub.group_color(tab.id),
            })
            .collect();
        candidates.sort_by_key(|candidate| !candidate.linked);
        candidates
    }

    /// The color of a linked terminal's group; `None` without links.
    pub(super) fn link_color(&self, id: TerminalId) -> Option<u8> {
        self.hub.group_color(id)
    }

    pub(super) fn link_message(&mut self, message: LinkMessage) {
        match message {
            LinkMessage::Open(id) => {
                self.close_forms();
                self.link_dialog = Some(id);
            }
            LinkMessage::Toggle(other) => {
                let Some(id) = self.link_dialog else { return };
                self.link_error = None;
                if self.hub.peers(id).iter().any(|peer| peer.id == other) {
                    self.hub.disconnect(id, other);
                } else if let (Some(first), Some(second)) = (self.peer(id), self.peer(other))
                    && let Err(error) = self.hub.connect(first, second)
                {
                    self.link_error = Some(format!("Cannot open the link: {error}"));
                }
            }
            LinkMessage::Rights(rights) => {
                if let Some(id) = self.link_dialog {
                    self.hub.set_rights(id, rights);
                }
            }
            LinkMessage::Decide { id, allow } => {
                let shown = self.approvals.front().is_some_and(|approval| approval.id == id);
                if !shown || (allow && self.approval_shown.elapsed() < APPROVAL_PAUSE) {
                    return;
                }
                self.approvals.pop_front();
                self.approval_shown = std::time::Instant::now();
                self.hub.decide(id, allow);
            }
            LinkMessage::Event(LinkEvent::Approval(approval)) => {
                if self.approvals.is_empty() {
                    self.approval_shown = std::time::Instant::now();
                }
                self.approvals.push_back(approval);
            }
            LinkMessage::Event(LinkEvent::Settled(id)) => {
                if self.approvals.front().is_some_and(|approval| approval.id == id) {
                    self.approval_shown = std::time::Instant::now();
                }
                self.approvals.retain(|approval| approval.id != id);
            }
            // The journal changed; the next view shows it.
            LinkMessage::Event(LinkEvent::Changed) => {}
        }
    }

    /// Lets a new terminal reach its links once it has any. Inside a sandbox the folder
    /// and the command are mounted; outside, the variables point at them.
    pub(super) fn prepare_link(&self, id: TerminalId, sandboxed: bool) -> Option<(PathBuf, PathBuf)> {
        let folder = self.hub.prepare(id).ok()?;
        // Linux shows the program itself to a sandbox under the commands' names; Windows sandboxes
        // read the folder of scripts that start it, as terminals outside do.
        let command = if sandboxed && cfg!(unix) { crate::executable::installed().ok()? } else { self.hub.command_folder().ok()? };
        Some((folder, command))
    }

    /// Adds the link's variables to a launch outside a sandbox.
    pub(super) fn link_environment(launch: &mut Launch, folder: &std::path::Path, commands: &std::path::Path) {
        let mut paths = vec![commands.to_path_buf()];
        paths.extend(std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect::<Vec<_>>()).unwrap_or_default());
        if let Ok(path) = std::env::join_paths(paths) {
            launch.env.push(("PATH".to_owned(), path.to_string_lossy().into_owned()));
        }
        launch.env.push((link::SOCKET_VARIABLE.to_owned(), folder.join(link::SOCKET).display().to_string()));
        let usage = folder.join(crate::usage::FOLDER).join(crate::usage::FILE);
        launch.env.push((crate::usage::VARIABLE.to_owned(), usage.display().to_string()));
    }

    pub(super) fn link_mount<'a>(link: Option<&'a (PathBuf, PathBuf)>) -> Option<LinkMount<'a>> {
        link.map(|(folder, command)| LinkMount { folder, command })
    }

    /// Takes closed terminals out of their links.
    pub(super) fn forget_terminals(&mut self, ids: impl IntoIterator<Item = TerminalId>) {
        for id in ids {
            self.hub.remove(id);
            if self.link_dialog == Some(id) {
                self.link_dialog = None;
            }
        }
    }
}

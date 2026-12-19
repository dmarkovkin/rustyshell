//! Links: the user joins terminals in pairs, and linked terminals read and type into each other
//! and leave messages through the `rustyshell-link` command. A link is not passed on: with A–B
//! and B–C, A still cannot reach C.
//!
//! Each terminal has a folder of its own, which a sandbox sees as `/run/rustyshell`. Its first
//! link puts a socket there; losing its last removes it and cuts the connections. The server
//! knows the caller by the socket it came through, so a terminal cannot speak for another, and a
//! terminal without links has nothing to connect to.

pub mod client;
pub mod protocol;
mod server;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};

use iced::futures::channel::mpsc::UnboundedSender;

use crate::terminal::TerminalId;
use crate::terminal::handle::TerminalHandle;

pub const SOCKET: &str = "link.sock";
/// Where a sandbox sees its folder and the command.
pub const SANDBOX_FOLDER: &str = "/run/rustyshell";
pub const SANDBOX_BIN: &str = "/run/rustyshell-bin";
pub const COMMAND: &str = "rustyshell-link";
pub const SOCKET_VARIABLE: &str = "RUSTYSHELL_LINK";
const INBOX_LIMIT: usize = 100;
const JOURNAL_LIMIT: usize = 50;
/// How much of a typed text a journal line shows.
const JOURNAL_TEXT: usize = 120;

/// What other members may do with a terminal. Every member may read the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rights {
    Read,
    Type,
    /// Typing waits for the user's approval.
    Ask,
}

impl Rights {
    pub const ALL: [Self; 3] = [Self::Read, Self::Ask, Self::Type];

    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Type => "type",
            Self::Ask => "type after approval",
        }
    }
}

/// What a member can reach outside its links, for the warnings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Offline,
    Sandbox,
    /// A full-access terminal or a remote shell.
    Outside,
}

impl Reach {
    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Sandbox => "sandbox",
            Self::Outside => "outside",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberView {
    pub id: TerminalId,
    pub name: String,
    pub rights: Rights,
    pub reach: Reach,
    /// The terminal's color among the linked ones, which its peers show as a dot.
    pub color: u8,
}

/// A request to type that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub id: u64,
    pub from: String,
    pub to: String,
    pub text: String,
    pub enter: bool,
}

#[derive(Debug, Clone)]
pub enum LinkEvent {
    Approval(Approval),
    /// A request to type is over, answered or not, and no longer waits for the user.
    Settled(u64),
    /// Something new is in the journal.
    Changed,
}

struct Member {
    name: String,
    color: u8,
    rights: Rights,
    reach: Reach,
    handle: TerminalHandle,
    inbox: VecDeque<(String, String)>,
    stop: Arc<AtomicBool>,
}

/// A request to type that waits for the user's answer.
struct Pending {
    caller: TerminalId,
    target: TerminalId,
    answer: mpsc::Sender<bool>,
}

#[derive(Default)]
struct State {
    members: HashMap<TerminalId, Member>,
    /// Linked pairs, the smaller id first.
    links: BTreeSet<(TerminalId, TerminalId)>,
    approvals: HashMap<u64, Pending>,
    next_approval: u64,
    journal: VecDeque<String>,
}

#[derive(Clone)]
pub struct Hub {
    state: Arc<Mutex<State>>,
    events: UnboundedSender<LinkEvent>,
    folder: PathBuf,
}

/// A name a command line takes without quotes: letters, digits, `-` and `_`.
fn slug(label: &str) -> String {
    let mut name = String::new();
    for character in label.trim().to_lowercase().chars() {
        if character.is_alphanumeric() || character == '_' {
            name.push(character);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_matches('-').to_owned();
    if name.is_empty() { "terminal".to_owned() } else { name }
}

impl Hub {
    /// Each running instance keeps its sockets in a folder of its own under `base`, so a second
    /// window leaves the first one's links alone. Folders of instances that ended are cleared.
    pub fn new(base: PathBuf, events: UnboundedSender<LinkEvent>) -> Self {
        let own = std::process::id();
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                let pid = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok());
                if pid.is_some_and(|pid| pid != own && !crate::executable::running(pid)) {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        let folder = base.join(own.to_string());
        let _ = std::fs::remove_dir_all(&folder);
        Self { state: Arc::default(), events, folder }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The folder of this instance, which holds one folder for each terminal.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The folder a terminal sees as its own.
    pub fn terminal_folder(&self, id: TerminalId) -> PathBuf {
        self.folder.join(id.to_string())
    }

    pub fn socket(&self, id: TerminalId) -> PathBuf {
        self.terminal_folder(id).join(SOCKET)
    }

    /// Makes the folder a new terminal gets, before it starts.
    pub fn prepare(&self, id: TerminalId) -> io::Result<PathBuf> {
        let folder = self.terminal_folder(id);
        private_folder(&folder)?;
        // Where a Claude Code in the terminal leaves its usage; a sandbox may write only here.
        private_folder(&folder.join(crate::usage::FOLDER))?;
        Ok(folder)
    }

    /// Where the command for terminals outside a sandbox lives.
    pub fn command_folder(&self) -> io::Result<PathBuf> {
        let folder = self.folder.join("bin");
        private_folder(&folder)?;
        install_command(&folder)?;
        Ok(folder)
    }

    /// Forgets a closed terminal and every link it had.
    pub fn remove(&self, id: TerminalId) {
        for peer in self.peers(id) {
            self.disconnect(id, peer.id);
        }
        self.leave(id);
        let _ = std::fs::remove_dir_all(self.terminal_folder(id));
    }

    fn unique_name(state: &State, id: TerminalId, label: &str) -> String {
        let base = slug(label);
        let taken = |name: &str| state.members.iter().any(|(other, member)| *other != id && member.name == name);
        (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|name| !taken(name)).unwrap_or(base)
    }

    /// Opens a terminal's socket when it gets its first link.
    fn join(&self, peer: Peer) -> io::Result<()> {
        if self.lock().members.contains_key(&peer.id) {
            return Ok(());
        }
        private_folder(&self.terminal_folder(peer.id))?;
        let stop = Arc::new(AtomicBool::new(false));
        server::listen(self.clone(), peer.id, &self.socket(peer.id), stop.clone())?;
        let mut state = self.lock();
        let name = Self::unique_name(&state, peer.id, &peer.label);
        let rights = default_rights(peer.reach);
        // The first color no other linked terminal wears, so a pair is told apart from another.
        let used: Vec<u8> = state.members.values().map(|member| member.color).collect();
        let color = (0..u8::MAX).find(|color| !used.contains(color)).unwrap_or(0);
        let member = Member { name, color, rights, reach: peer.reach, handle: peer.handle, inbox: VecDeque::new(), stop };
        state.members.insert(peer.id, member);
        Ok(())
    }

    /// Closes a terminal's socket: open connections get no further answers.
    fn leave(&self, id: TerminalId) {
        let removed = self.lock().members.remove(&id);
        if let Some(member) = removed {
            member.stop.store(true, Ordering::Release);
            server::wake(&self.socket(id));
            let _ = std::fs::remove_file(self.socket(id));
        }
    }

    /// Links two terminals.
    pub fn connect(&self, first: Peer, second: Peer) -> io::Result<()> {
        let pair = ordered(first.id, second.id);
        if pair.0 == pair.1 {
            return Ok(());
        }
        self.join(first)?;
        self.join(second)?;
        let mut state = self.lock();
        if state.links.insert(pair) {
            let entry = format!("{} linked with {}", state.members[&pair.0].name, state.members[&pair.1].name);
            state.journal_push(entry);
        }
        drop(state);
        let _ = self.events.unbounded_send(LinkEvent::Changed);
        Ok(())
    }

    /// Unlinks two terminals. One left without links loses its socket.
    pub fn disconnect(&self, first: TerminalId, second: TerminalId) {
        let pair = ordered(first, second);
        let mut state = self.lock();
        if !state.links.remove(&pair) {
            return;
        }
        let names = (state.members.get(&pair.0).map(|m| m.name.clone()), state.members.get(&pair.1).map(|m| m.name.clone()));
        if let (Some(a), Some(b)) = names {
            state.journal_push(format!("{a} unlinked from {b}"));
        }
        // Requests to type across this link are over: dropping the answer's sender refuses them.
        state.approvals.retain(|_, pending| ordered(pending.caller, pending.target) != pair);
        let lonely: Vec<TerminalId> = [pair.0, pair.1].into_iter().filter(|id| !state.links.iter().any(|(a, b)| a == id || b == id)).collect();
        drop(state);
        for id in lonely {
            self.leave(id);
        }
        let _ = self.events.unbounded_send(LinkEvent::Changed);
    }

    pub fn set_rights(&self, id: TerminalId, rights: Rights) {
        if let Some(member) = self.lock().members.get_mut(&id) {
            member.rights = rights;
        }
    }

    pub fn rename(&self, id: TerminalId, label: &str) {
        let mut state = self.lock();
        let name = Self::unique_name(&state, id, label);
        if let Some(member) = state.members.get_mut(&id) {
            member.name = name;
        }
    }

    /// The terminal as the link window shows it, when it has links.
    pub fn member(&self, id: TerminalId) -> Option<MemberView> {
        self.lock().members.get(&id).map(|member| member.view(id))
    }

    /// The color of the group `id` belongs to: every terminal it reaches through any chain of
    /// links shares it, as the smallest color among them, so a merged group keeps one.
    pub fn group_color(&self, id: TerminalId) -> Option<u8> {
        let state = self.lock();
        state.members.get(&id)?;
        let mut group = vec![id];
        let mut index = 0;
        while let Some(&current) = group.get(index) {
            for peer in state.peer_ids(current) {
                if !group.contains(&peer) {
                    group.push(peer);
                }
            }
            index += 1;
        }
        group.iter().filter_map(|member| Some(state.members.get(member)?.color)).min()
    }

    /// The terminals linked with `id`, by name.
    pub fn peers(&self, id: TerminalId) -> Vec<MemberView> {
        let state = self.lock();
        let mut peers: Vec<MemberView> = state.peer_ids(id).into_iter().filter_map(|peer| Some(state.members.get(&peer)?.view(peer))).collect();
        peers.sort_by(|a, b| a.name.cmp(&b.name));
        peers
    }

    pub fn journal(&self) -> Vec<String> {
        self.lock().journal.iter().cloned().collect()
    }

    /// The user's answer to a request to type.
    pub fn decide(&self, approval: u64, allow: bool) {
        if let Some(pending) = self.lock().approvals.remove(&approval) {
            let _ = pending.answer.send(allow);
        }
    }
}

/// A terminal to link: what the hub needs to serve it.
pub struct Peer {
    pub id: TerminalId,
    pub label: String,
    pub reach: Reach,
    pub handle: TerminalHandle,
}

fn ordered(first: TerminalId, second: TerminalId) -> (TerminalId, TerminalId) {
    (first.min(second), first.max(second))
}

/// A character that changes what is typed without showing in a line of text: the controls that
/// reorder text or take no room.
fn is_hidden(character: char) -> bool {
    matches!(character, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// A text to type as a person can check it: every line break is marked, as a terminal may take
/// it for Enter, control characters are written out, such as `^C`, and hidden ones named.
pub fn visible(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' | '\n' => {
                if character == '\r' && characters.peek() == Some(&'\n') {
                    characters.next();
                }
                shown.push_str("⏎\n");
            }
            '\u{7f}' => shown.push_str("^?"),
            control if control.is_ascii_control() => {
                shown.push('^');
                shown.push(char::from(control as u8 ^ 0x40));
            }
            other if other.is_control() || is_hidden(other) => shown.push_str(&format!("<U+{:04X}>", other as u32)),
            other => shown.push(other),
        }
    }
    shown
}

/// The start of a typed text on one line, for the journal.
fn brief(text: &str, enter: bool) -> String {
    let shown = visible(text).replace('\n', " ");
    let mut line: String = shown.chars().take(JOURNAL_TEXT).collect();
    if shown.chars().nth(JOURNAL_TEXT).is_some() {
        line.push('…');
    }
    if enter {
        line.push_str(" ⏎");
    }
    line
}

/// Terminals outside a sandbox can do harm through their input, so typing into them waits for
/// the user unless they choose otherwise.
pub fn default_rights(reach: Reach) -> Rights {
    if reach == Reach::Outside { Rights::Ask } else { Rights::Type }
}

impl Member {
    fn view(&self, id: TerminalId) -> MemberView {
        MemberView { id, name: self.name.clone(), rights: self.rights, reach: self.reach, color: self.color }
    }
}

impl State {
    fn peer_ids(&self, id: TerminalId) -> Vec<TerminalId> {
        self.links.iter().filter_map(|&(a, b)| if a == id { Some(b) } else if b == id { Some(a) } else { None }).collect()
    }

    fn linked(&self, first: TerminalId, second: TerminalId) -> bool {
        self.links.contains(&ordered(first, second))
    }

    fn journal_push(&mut self, line: String) {
        if self.journal.len() == JOURNAL_LIMIT {
            self.journal.pop_front();
        }
        self.journal.push_back(line);
    }
}

#[cfg(unix)]
fn private_folder(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// Folders under the user's profile are private on Windows already.
#[cfg(not(unix))]
fn private_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)
}

/// The commands a terminal finds on its `PATH`, each with the word that starts this program as it.
const COMMANDS: [(&str, &str); 2] = [(COMMAND, "link"), (crate::usage::COMMAND, crate::usage::WORD)];

/// `rustyshell-link` and `rustyshell-usage` are this program under other names.
#[cfg(unix)]
fn install_command(folder: &Path) -> io::Result<()> {
    let program = crate::executable::installed()?;
    for (command, _) in COMMANDS {
        let link = folder.join(command);
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&program, link)?;
    }
    Ok(())
}

/// Two files for each command: one ending in `.cmd` for PowerShell and the command prompt, and
/// a script without an ending for the shell of Git for Windows, which agents and Claude Code's
/// status line use.
#[cfg(not(unix))]
fn install_command(folder: &Path) -> io::Result<()> {
    let program = crate::executable::installed()?;
    let quoted = program.display().to_string().replace('\\', "/").replace('\'', "'\\''");
    for (command, word) in COMMANDS {
        std::fs::write(folder.join(format!("{command}.cmd")), format!("@\"{}\" {word} %*\r\n", program.display()))?;
        std::fs::write(folder.join(command), format!("#!/bin/sh\nexec '{quoted}' {word} \"$@\"\n"))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

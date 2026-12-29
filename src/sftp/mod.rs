//! Files on a server, through the system's `ssh`.
//!
//! `ssh -s … sftp` signs in and carries the bytes; this program only speaks SFTP over its input
//! and output, so it still opens no connection of its own and sees no password.

pub mod channel;
pub mod process;
#[cfg(test)]
pub mod tests;
pub mod transfer;
pub mod tree;
pub mod wire;

use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use process::Process;
use wire::{Attributes, Builder, Kind, Reader};

/// The largest packet taken. OpenSSH sends none above 256 KiB.
const MAX_PACKET: u32 = 1024 * 1024;
/// Packets that wait to be read. More than a session ever has under way.
const QUEUE: usize = 256;
/// How much one request reads or writes, which every server allows.
const CHUNK: u32 = 32 * 1024;
/// Requests under way at once, so a distant server does not wait for each.
const WINDOW: usize = 64;
/// How long a silent server is waited for.
const SILENCE: Duration = Duration::from_secs(45);
/// How often a waiting session looks whether it was cancelled.
const STEP: Duration = Duration::from_millis(100);
/// A folder with more entries is shown cut off.
pub const MAX_ENTRIES: usize = 10_000;

/// A path on a server: bytes, as Unix has them, whatever the system here.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RemotePath(Vec<u8>);

impl RemotePath {
    pub fn new(path: impl Into<Vec<u8>>) -> Self {
        Self(path.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn join(&self, name: &[u8]) -> Self {
        let mut path = self.0.clone();
        if !path.ends_with(b"/") {
            path.push(b'/');
        }
        path.extend(name);
        Self(path)
    }

    /// The last part of the path, or the path itself for the root.
    pub fn name(&self) -> &[u8] {
        let trimmed = self.trimmed();
        match trimmed.iter().rposition(|byte| *byte == b'/') {
            Some(_) if trimmed.len() == 1 => trimmed,
            Some(at) => &trimmed[at + 1..],
            None => trimmed,
        }
    }

    pub fn parent(&self) -> Option<Self> {
        let trimmed = self.trimmed();
        let at = trimmed.iter().rposition(|byte| *byte == b'/')?;
        match (at, trimmed.len()) {
            (0, 1) => None,
            (0, _) => Some(Self::new("/")),
            _ => Some(Self::new(&trimmed[..at])),
        }
    }

    fn trimmed(&self) -> &[u8] {
        let end = self.0.iter().rposition(|byte| *byte != b'/').map_or(1, |at| at + 1);
        &self.0[..end.min(self.0.len())]
    }
}

impl fmt::Display for RemotePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&String::from_utf8_lossy(&self.0))
    }
}

impl fmt::Debug for RemotePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}", String::from_utf8_lossy(&self.0))
    }
}

/// Why something with a server's files did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The connection is of no more use.
    Lost(String),
    /// The server said no to one request; the connection goes on.
    Refused { code: u32, words: String },
    /// Something on this computer.
    Local(String),
    Cancelled,
}

impl Error {
    /// Whether the session can take further requests.
    pub fn ends_session(&self) -> bool {
        matches!(self, Self::Lost(_))
    }

    fn not_there(&self) -> bool {
        matches!(self, Self::Refused { code: wire::STATUS_NO_FILE, .. })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lost(reason) | Self::Local(reason) => formatter.write_str(reason),
            Self::Refused { code: wire::STATUS_NO_FILE, .. } => formatter.write_str("it is not there"),
            Self::Refused { code: wire::STATUS_DENIED, .. } => formatter.write_str("permission denied"),
            Self::Refused { words, .. } if !words.is_empty() => formatter.write_str(words),
            Self::Refused { code, .. } => write!(formatter, "the server refused (code {code})"),
            Self::Cancelled => formatter.write_str("cancelled"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Local(error.to_string())
    }
}

fn garbled() -> Error {
    Error::Lost("The server's answer makes no sense. If its shell prints text at the start, that text gets in the way.".to_owned())
}

/// An entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: Vec<u8>,
    pub attributes: Attributes,
    /// It is a link; `attributes` are those of what it points to, if that is there.
    pub link: bool,
}

/// What a folder holds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// There was more than [`MAX_ENTRIES`].
    pub cut: bool,
}

struct Packet {
    kind: u8,
    body: Vec<u8>,
}

/// An answer to a request.
enum Reply {
    Status { code: u32, words: String },
    Handle(Vec<u8>),
    Data(Vec<u8>),
    Names(Vec<(Vec<u8>, Attributes)>),
    Attributes(Attributes),
}

impl Reply {
    fn read(kind: u8, reader: &mut Reader<'_>) -> Option<Self> {
        Some(match kind {
            wire::STATUS => {
                let code = reader.number()?;
                // Old servers leave the words out.
                let words = reader.bytes().map(|words| plain(&String::from_utf8_lossy(words))).unwrap_or_default();
                Self::Status { code, words }
            }
            wire::HANDLE => Self::Handle(reader.bytes()?.to_vec()),
            wire::DATA => Self::Data(reader.bytes()?.to_vec()),
            wire::ATTRS => Self::Attributes(reader.attributes()?),
            wire::NAME => {
                let count = reader.number()?;
                let mut names = Vec::new();
                for _ in 0..count {
                    let name = reader.bytes()?.to_vec();
                    // The line `ls -l` would print.
                    reader.bytes()?;
                    names.push((name, reader.attributes()?));
                }
                Self::Names(names)
            }
            _ => return None,
        })
    }

    /// The error an answer that was not asked for stands for.
    fn unexpected(self) -> Error {
        match self {
            Self::Status { code, words } => Error::Refused { code, words },
            _ => garbled(),
        }
    }

    fn done(self) -> Result<(), Error> {
        match self {
            Self::Status { code: wire::STATUS_OK, .. } => Ok(()),
            other => Err(other.unexpected()),
        }
    }
}

/// Words of a server in one line, without anything that could mislead.
pub(crate) fn plain(words: &str) -> String {
    words.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).take(300).collect::<String>().trim().to_owned()
}

/// Reads packets until the server ends, away from who waits for them, so a wait can end by
/// itself.
fn read_packets(mut from: impl Read, to: &SyncSender<Option<Packet>>) {
    let mut next = || -> Option<Result<Packet, ()>> {
        let mut head = [0; 5];
        from.read_exact(&mut head).ok()?;
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        if !(1..=MAX_PACKET).contains(&length) {
            return Some(Err(()));
        }
        let mut body = vec![0; length as usize - 1];
        from.read_exact(&mut body).ok()?;
        Some(Ok(Packet { kind: head[4], body }))
    };
    while let Some(packet) = next() {
        let garbled = packet.is_err();
        if to.send(packet.ok()).is_err() || garbled {
            return;
        }
    }
}

/// A conversation with a server's file service.
pub struct Session {
    writer: Box<dyn Write + Send>,
    /// `None` stands for bytes that are no packet.
    packets: Receiver<Option<Packet>>,
    next: u32,
    /// Set from outside to end what the session is doing.
    cancel: Arc<AtomicBool>,
    silence: Duration,
    process: Option<Process>,
}

/// A file open on the server.
struct Handle(Vec<u8>);

impl Session {
    /// Greets the server that reads `writer` and writes to `reader`.
    fn over(reader: impl Read + Send + 'static, writer: impl Write + Send + 'static, process: Option<Process>, silence: Duration, cancel: Arc<AtomicBool>) -> Result<Self, Error> {
        let (sender, packets) = sync_channel(QUEUE);
        std::thread::Builder::new().name("sftp".to_owned()).spawn(move || read_packets(reader, &sender))?;
        let mut session = Self { writer: Box::new(writer), packets, next: 0, cancel, silence, process };
        session.send(Builder::new(wire::INIT).number(wire::PROTOCOL))?;
        let hello = session.receive()?;
        let version = Reader(&hello.body).number();
        if hello.kind != wire::VERSION || version.is_none_or(|version| version < wire::PROTOCOL) {
            return Err(garbled());
        }
        Ok(session)
    }

    /// Runs the program that carries the conversation, which is `ssh`. The server has `patience`
    /// to let it in, and `cancel` ends that wait.
    pub fn start(command: std::process::Command, patience: Duration, cancel: Arc<AtomicBool>) -> Result<Self, Error> {
        let (process, reader, writer) = Process::start(command)?;
        let mut session = Self::over(reader, writer, Some(process), patience, cancel)?;
        session.silence = SILENCE;
        Ok(session)
    }

    pub fn cancelled_by(&mut self, cancel: Arc<AtomicBool>) {
        self.cancel = cancel;
    }

    /// Ends the program that carries the session, also while a request is stuck.
    pub fn killer(&self) -> Option<process::Killer> {
        self.process.as_ref().map(Process::killer)
    }

    fn lost(&self) -> Error {
        let reason = self.process.as_ref().and_then(Process::reason);
        Error::Lost(reason.unwrap_or_else(|| "The connection to the server was lost.".to_owned()))
    }

    fn send(&mut self, packet: Builder) -> Result<(), Error> {
        self.writer.write_all(&packet.finish()).and_then(|()| self.writer.flush()).map_err(|_| self.lost())
    }

    fn receive(&mut self) -> Result<Packet, Error> {
        let started = Instant::now();
        loop {
            match self.packets.recv_timeout(STEP) {
                Ok(Some(packet)) => return Ok(packet),
                Ok(None) => return Err(garbled()),
                Err(RecvTimeoutError::Disconnected) => return Err(self.lost()),
                Err(RecvTimeoutError::Timeout) if self.cancel.load(Ordering::Acquire) => return Err(Error::Cancelled),
                Err(RecvTimeoutError::Timeout) if started.elapsed() > self.silence => {
                    return Err(Error::Lost("The server does not answer.".to_owned()));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Sends a request and returns the number its answer will have.
    fn request(&mut self, kind: u8, rest: impl FnOnce(Builder) -> Builder) -> Result<u32, Error> {
        self.next = self.next.wrapping_add(1);
        let id = self.next;
        self.send(rest(Builder::new(kind).number(id)))?;
        Ok(id)
    }

    fn reply(&mut self) -> Result<(u32, Reply), Error> {
        let packet = self.receive()?;
        let mut reader = Reader(&packet.body);
        let id = reader.number().ok_or_else(garbled)?;
        let reply = Reply::read(packet.kind, &mut reader).ok_or_else(garbled)?;
        Ok((id, reply))
    }

    /// Asks and waits. Answers to requests given up earlier are passed over.
    fn ask(&mut self, kind: u8, rest: impl FnOnce(Builder) -> Builder) -> Result<Reply, Error> {
        let asked = self.request(kind, rest)?;
        loop {
            let (id, reply) = self.reply()?;
            if id == asked {
                return Ok(reply);
            }
        }
    }

    /// The full path of `path`, where `.` is the folder the server starts in.
    pub fn resolve(&mut self, path: &RemotePath) -> Result<RemotePath, Error> {
        match self.ask(wire::REALPATH, |packet| packet.path(path))? {
            Reply::Names(names) => names.into_iter().next().map(|(name, _)| RemotePath(name)).ok_or_else(garbled),
            other => Err(other.unexpected()),
        }
    }

    /// What `path` is, or what it points to if it is a link.
    pub fn look(&mut self, path: &RemotePath) -> Result<Attributes, Error> {
        match self.ask(wire::STAT, |packet| packet.path(path))? {
            Reply::Attributes(found) => Ok(found),
            other => Err(other.unexpected()),
        }
    }

    /// The same, or `None` when nothing is there. A link that leads nowhere is there.
    fn look_if_there(&mut self, path: &RemotePath) -> Result<Option<Attributes>, Error> {
        match self.look(path) {
            Ok(found) => Ok(Some(found)),
            Err(error) if error.not_there() => match self.ask(wire::LSTAT, |packet| packet.path(path))? {
                Reply::Attributes(found) => Ok(Some(found)),
                other => match other.unexpected() {
                    error if error.not_there() => Ok(None),
                    error => Err(error),
                },
            },
            Err(error) => Err(error),
        }
    }

    fn open_with(&mut self, kind: u8, rest: impl FnOnce(Builder) -> Builder) -> Result<Handle, Error> {
        match self.ask(kind, rest)? {
            Reply::Handle(handle) => Ok(Handle(handle)),
            other => Err(other.unexpected()),
        }
    }

    fn open(&mut self, path: &RemotePath, how: u32, mode: Option<u32>) -> Result<Handle, Error> {
        self.open_with(wire::OPEN, |packet| packet.path(path).number(how).permissions(mode))
    }

    fn close(&mut self, handle: &Handle) -> Result<(), Error> {
        self.ask(wire::CLOSE, |packet| packet.bytes(&handle.0))?.done()
    }

    /// Closes a file that was read, unless the session is gone. Nothing depends on the answer,
    /// which the next request passes over.
    fn leave(&mut self, handle: &Handle, result: &Result<(), Error>) {
        if !result.as_ref().is_err_and(Error::ends_session) {
            let _ = self.request(wire::CLOSE, |packet| packet.bytes(&handle.0));
        }
    }

    fn make_folder(&mut self, path: &RemotePath) -> Result<(), Error> {
        self.ask(wire::MKDIR, |packet| packet.path(path).permissions(None))?.done()
    }

    fn remove_file(&mut self, path: &RemotePath) -> Result<(), Error> {
        self.ask(wire::REMOVE, |packet| packet.path(path))?.done()
    }

    /// The entries of a folder as they are, links as links.
    fn read_folder(&mut self, folder: &RemotePath) -> Result<Listing, Error> {
        let handle = self.open_with(wire::OPENDIR, |packet| packet.path(folder))?;
        let mut listing = Listing::default();
        let result = loop {
            match self.ask(wire::READDIR, |packet| packet.bytes(&handle.0)) {
                Ok(Reply::Names(names)) => {
                    // An answer without names would be asked for again without end.
                    if names.is_empty() {
                        break Ok(());
                    }
                    // A name with a slash is a path to somewhere else, which no folder holds.
                    let real = names.into_iter().filter(|(name, _)| !matches!(name.as_slice(), b"" | b"." | b"..") && !name.contains(&b'/') && !name.contains(&0));
                    listing.entries.extend(real.map(|(name, attributes)| Entry { name, link: attributes.kind() == Kind::Link, attributes }));
                    if listing.entries.len() > MAX_ENTRIES {
                        listing.entries.truncate(MAX_ENTRIES);
                        listing.cut = true;
                        break Ok(());
                    }
                }
                Ok(Reply::Status { code: wire::STATUS_EOF, .. }) => break Ok(()),
                Ok(other) => break Err(other.unexpected()),
                Err(error) => break Err(error),
            }
        };
        if result.as_ref().is_err_and(Error::ends_session) {
            return Err(result.expect_err("checked"));
        }
        self.close(&handle)?;
        result.map(|()| listing)
    }

    /// The entries of a folder, where a link stands for what it points to.
    pub fn list(&mut self, folder: &RemotePath) -> Result<Listing, Error> {
        let mut listing = self.read_folder(folder)?;
        let links: Vec<usize> = (0..listing.entries.len()).filter(|index| listing.entries[*index].link).collect();
        // Asked for together, or a folder of links on a distant server would take a while.
        for some in links.chunks(WINDOW) {
            let mut asked = HashMap::new();
            for index in some {
                let path = folder.join(&listing.entries[*index].name);
                asked.insert(self.request(wire::STAT, |packet| packet.path(&path))?, *index);
            }
            while !asked.is_empty() {
                let (id, reply) = self.reply()?;
                if let (Some(index), Reply::Attributes(found)) = (asked.remove(&id), reply) {
                    listing.entries[index].attributes = found;
                }
            }
        }
        Ok(listing)
    }

    /// Reads a file up to `size`, or to its end where the server knows no size, as for those in
    /// `/proc`. The parts come in any order.
    fn read_file(&mut self, handle: &Handle, size: u64, mut take: impl FnMut(u64, &[u8]) -> Result<(), Error>) -> Result<(), Error> {
        let end = if size == 0 { u64::MAX } else { size };
        // Without a size, one part at a time finds the end.
        let window = if size == 0 { 1 } else { WINDOW };
        let mut asked: HashMap<u32, (u64, u32)> = HashMap::new();
        let mut again: Vec<(u64, u32)> = Vec::new();
        let mut next = 0;
        let mut ended = false;
        loop {
            while asked.len() < window {
                let (at, count) = match again.pop() {
                    Some(part) => part,
                    None if next < end && !ended => {
                        let count = (end - next).min(u64::from(CHUNK)) as u32;
                        next += u64::from(count);
                        (next - u64::from(count), count)
                    }
                    None => break,
                };
                let id = self.request(wire::READ, |packet| packet.bytes(&handle.0).long(at).number(count))?;
                asked.insert(id, (at, count));
            }
            if asked.is_empty() {
                return Ok(());
            }
            if self.cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let (id, reply) = self.reply()?;
            let Some((at, count)) = asked.remove(&id) else { continue };
            match reply {
                Reply::Data(data) if data.is_empty() || data.len() > count as usize => return Err(garbled()),
                Reply::Data(data) => {
                    take(at, &data)?;
                    let read = data.len() as u32;
                    if read < count {
                        again.push((at + u64::from(read), count - read));
                    }
                }
                // Shorter than it was when it was listed.
                Reply::Status { code: wire::STATUS_EOF, .. } => ended = true,
                other => return Err(other.unexpected()),
            }
        }
    }

    /// The first `limit` bytes of a file.
    pub fn read_start(&mut self, path: &RemotePath, size: u64, limit: usize) -> Result<Vec<u8>, Error> {
        let handle = self.open(path, wire::OPEN_READ, None)?;
        let mut bytes: Vec<u8> = Vec::new();
        let mut full = false;
        let result = self.read_file(&handle, size.min(limit as u64), |at, data| {
            let end = at as usize + data.len();
            if end > limit {
                full = true;
                return Err(Error::Cancelled);
            }
            if bytes.len() < end {
                bytes.resize(end, 0);
            }
            bytes[at as usize..end].copy_from_slice(data);
            Ok(())
        });
        self.leave(&handle, &result);
        match result {
            Err(Error::Cancelled) if full => {}
            other => other?,
        }
        Ok(bytes)
    }

    /// Writes what `from` holds, telling `wrote` how much the server has.
    fn write_file(&mut self, handle: &Handle, mut from: impl Read, mut wrote: impl FnMut(u64)) -> Result<(), Error> {
        let mut asked: HashMap<u32, u64> = HashMap::new();
        let mut buffer = vec![0; CHUNK as usize];
        let mut at = 0;
        let mut ended = false;
        loop {
            while !ended && asked.len() < WINDOW {
                let count = read_full(&mut from, &mut buffer)?;
                ended = count < buffer.len();
                if count > 0 {
                    let id = self.request(wire::WRITE, |packet| packet.bytes(&handle.0).long(at).bytes(&buffer[..count]))?;
                    asked.insert(id, count as u64);
                    at += count as u64;
                }
            }
            if asked.is_empty() {
                return Ok(());
            }
            if self.cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let (id, reply) = self.reply()?;
            let Some(count) = asked.remove(&id) else { continue };
            reply.done()?;
            wrote(count);
        }
    }
}

/// Fills the buffer, or as much of it as there is.
fn read_full(from: &mut impl Read, buffer: &mut [u8]) -> Result<usize, Error> {
    let mut filled = 0;
    while filled < buffer.len() {
        match from.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(filled)
}

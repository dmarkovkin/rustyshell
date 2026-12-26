//! Copies files and folders between this computer and a server.
//!
//! First it is looked at what there is to copy and what lies in the way, so the user can be
//! asked once; then everything is copied.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

use super::wire::{self, Kind};
use super::{Error, RemotePath, Session, plain};

/// More files than this are refused rather than kept in memory.
const MAX_FILES: usize = 200_000;
const MAX_DEPTH: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Download { from: RemotePath, to: PathBuf },
    Upload { from: Vec<PathBuf>, to: RemotePath },
}

impl Request {
    pub fn uploads(&self) -> bool {
        matches!(self, Self::Upload { .. })
    }

    /// What is copied, in a few words.
    pub fn label(&self) -> String {
        match self {
            Self::Download { from, .. } => plain(&String::from_utf8_lossy(from.name())),
            Self::Upload { from, .. } => match from.as_slice() {
                [one] => one.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                some => format!("{} files", some.len()),
            },
        }
    }
}

/// A file to copy.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    remote: RemotePath,
    local: PathBuf,
    /// Its path below what was chosen, for messages.
    name: String,
    size: u64,
    mode: Option<u32>,
    /// Something of that name is there already.
    exists: bool,
}

/// What a request comes to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    uploads: bool,
    /// The folders to make, outer ones first, by where they are made.
    local_folders: Vec<PathBuf>,
    remote_folders: Vec<RemotePath>,
    files: Vec<Item>,
    /// What is not copied: links, devices, and names this computer cannot have.
    skipped: usize,
}

impl Plan {
    pub fn total(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    pub fn count(&self) -> usize {
        self.files.len()
    }

    /// How many files would be replaced.
    pub fn existing(&self) -> usize {
        self.files.iter().filter(|file| file.exists).count()
    }

    pub fn first_existing(&self) -> Option<&str> {
        self.files.iter().find(|file| file.exists).map(|file| file.name.as_str())
    }

    /// Leaves out the files that are there already.
    pub fn without_existing(mut self) -> Self {
        self.files.retain(|file| !file.exists);
        self
    }

    fn add(&mut self, item: Item) -> Result<(), Error> {
        if self.files.len() >= MAX_FILES {
            return Err(Error::Local(format!("more than {MAX_FILES} files; pack them into an archive first")));
        }
        self.files.push(item);
        Ok(())
    }
}

/// How far a transfer is, and the user's wish to end it.
#[derive(Debug, Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    pub cancel: Arc<AtomicBool>,
    /// It is over, so there is nothing left to cut off.
    pub ended: AtomicBool,
}

/// How a transfer ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub words: String,
    pub failed: bool,
}

/// Whether a file here can have the name one has on the server. A server is not trusted to name
/// files outside the chosen folder, nor to name a device of Windows.
fn local_name(name: &[u8]) -> Option<String> {
    let name = std::str::from_utf8(name).ok()?;
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return None;
    }
    if cfg!(windows) && !windows_allows(name) {
        return None;
    }
    Some(name.to_owned())
}

fn windows_allows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| stem.strip_prefix(prefix).is_some_and(|rest| rest.chars().count() == 1 && rest.chars().all(|digit| digit.is_ascii_digit() || "¹²³".contains(digit)));
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT");
    !device && !name.ends_with(['.', ' ']) && !name.chars().any(|letter| letter.is_control() || "<>:\"\\|?*".contains(letter))
}

#[cfg(unix)]
fn remote_name(path: &Path) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    path.file_name().map(|name| name.as_bytes().to_vec())
}

#[cfg(not(unix))]
fn remote_name(path: &Path) -> Option<Vec<u8>> {
    path.file_name().and_then(|name| name.to_str()).map(|name| name.as_bytes().to_vec())
}

#[cfg(unix)]
fn local_mode(metadata: &fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(metadata.permissions().mode() & 0o777)
}

#[cfg(not(unix))]
fn local_mode(_: &fs::Metadata) -> Option<u32> {
    None
}

fn in_the_way(name: &str) -> Error {
    Error::Local(format!("{name} is in the way: one is a folder and the other is not"))
}

/// Looks at what `request` comes to.
pub fn plan(session: &mut Session, request: &Request, cancel: &AtomicBool) -> Result<Plan, Error> {
    let plan = match request {
        Request::Download { from, to } => plan_download(session, from, to, cancel)?,
        Request::Upload { from, to } => plan_upload(session, from, to, cancel)?,
    };
    if plan.files.is_empty() && plan.local_folders.is_empty() && plan.remote_folders.is_empty() {
        return Err(Error::Local("there is nothing that can be copied".to_owned()));
    }
    Ok(plan)
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) { Err(Error::Cancelled) } else { Ok(()) }
}

fn plan_download(session: &mut Session, from: &RemotePath, to: &Path, cancel: &AtomicBool) -> Result<Plan, Error> {
    let mut plan = Plan::default();
    // The chosen one is followed when it is a link; those inside a folder are not.
    let found = session.look(from)?;
    let name = local_name(from.name()).ok_or_else(|| Error::Local("this computer cannot have a file of that name".to_owned()))?;
    let mut waiting = vec![(from.clone(), found, to.join(&name), name, 0)];
    while let Some((remote, attributes, local, name, depth)) = waiting.pop() {
        check(cancel)?;
        let there = fs::symlink_metadata(&local).ok().map(|_| local.is_dir());
        match attributes.kind() {
            Kind::File => {
                if there == Some(true) {
                    return Err(in_the_way(&name));
                }
                plan.add(Item { remote, local, name, size: attributes.size, mode: attributes.permissions(), exists: there.is_some() })?;
            }
            Kind::Folder if depth < MAX_DEPTH => {
                match there {
                    Some(false) => return Err(in_the_way(&name)),
                    Some(true) => {}
                    None => plan.local_folders.push(local.clone()),
                }
                let listing = session.read_folder(&remote)?;
                if listing.cut {
                    return Err(Error::Local(format!("{name} holds more files than can be listed; pack it into an archive first")));
                }
                for entry in listing.entries.into_iter().rev() {
                    match local_name(&entry.name) {
                        Some(own) => waiting.push((remote.join(&entry.name), entry.attributes, local.join(&own), format!("{name}/{own}"), depth + 1)),
                        None => plan.skipped += 1,
                    }
                }
            }
            _ => plan.skipped += 1,
        }
    }
    Ok(plan)
}

fn plan_upload(session: &mut Session, from: &[PathBuf], to: &RemotePath, cancel: &AtomicBool) -> Result<Plan, Error> {
    let mut plan = Plan { uploads: true, ..Plan::default() };
    let mut waiting = Vec::new();
    for path in from.iter().rev() {
        let metadata = fs::metadata(path).map_err(|error| Error::Local(format!("{}: {error}", path.display())))?;
        let name = remote_name(path).ok_or_else(|| Error::Local(format!("{} has no name to copy it under", path.display())))?;
        // A folder that is new on the server holds nothing that could be in the way.
        waiting.push((path.clone(), metadata, to.join(&name), String::from_utf8_lossy(&name).into_owned(), 0, true));
    }
    while let Some((local, metadata, remote, name, depth, parent_there)) = waiting.pop() {
        check(cancel)?;
        let there = if parent_there { session.look_if_there(&remote)? } else { None }.map(|found| found.kind() == Kind::Folder);
        if metadata.is_file() {
            if there == Some(true) {
                return Err(in_the_way(&name));
            }
            plan.add(Item { remote, local, name, size: metadata.len(), mode: local_mode(&metadata), exists: there.is_some() })?;
        } else if metadata.is_dir() && depth < MAX_DEPTH {
            match there {
                Some(false) => return Err(in_the_way(&name)),
                Some(true) => {}
                None => plan.remote_folders.push(remote.clone()),
            }
            let entries = fs::read_dir(&local).map_err(|error| Error::Local(format!("{name}: {error}")))?;
            // In the order of their names, which a folder does not keep.
            let mut inside = BTreeMap::new();
            for entry in entries {
                let entry = entry?;
                inside.insert(entry.path(), entry.metadata()?);
            }
            for (path, metadata) in inside.into_iter().rev() {
                // A link inside may lead to what was never meant to leave this computer.
                match remote_name(&path).filter(|_| !metadata.file_type().is_symlink()) {
                    Some(own) => {
                        let shown = format!("{name}/{}", String::from_utf8_lossy(&own));
                        waiting.push((path, metadata, remote.join(&own), shown, depth + 1, there.is_some()));
                    }
                    None => plan.skipped += 1,
                }
            }
        } else {
            plan.skipped += 1;
        }
    }
    Ok(plan)
}

/// Copies what was planned. A file that fails does not keep the others from being copied; a
/// lost connection and the user do.
pub fn run(session: &mut Session, plan: &Plan, progress: &Progress) -> Result<Outcome, Error> {
    let mut failed: Vec<String> = Vec::new();
    for folder in &plan.local_folders {
        fs::create_dir_all(folder).map_err(|error| Error::Local(format!("{}: {error}", folder.display())))?;
    }
    for folder in &plan.remote_folders {
        if let Err(error) = session.make_folder(folder) {
            // It may have been made since it was looked for.
            let there = !error.ends_session() && session.look(folder).is_ok_and(|found| found.kind() == Kind::Folder);
            if !there {
                return Err(match error {
                    Error::Refused { .. } => Error::Local(format!("{folder}: {error}")),
                    error => error,
                });
            }
        }
    }
    for file in &plan.files {
        check(&progress.cancel)?;
        let before = progress.bytes.load(Ordering::Relaxed);
        let result = if plan.uploads { upload(session, file, &progress.bytes) } else { download(session, file, &progress.bytes) };
        match result {
            Ok(()) => {}
            Err(Error::Cancelled) if plan.uploads && file.exists => {
                return Ok(Outcome { words: format!("Cancelled. {} is incomplete on the server.", file.name), failed: true });
            }
            Err(error @ (Error::Lost(_) | Error::Cancelled)) => return Err(error),
            Err(error) => {
                failed.push(format!("{}: {error}", file.name));
                // It counts as gone through, or the end would never be reached.
                progress.bytes.store(before + file.size, Ordering::Relaxed);
            }
        }
    }
    Ok(outcome(plan, &failed))
}

fn outcome(plan: &Plan, failed: &[String]) -> Outcome {
    let verb = if plan.uploads { "Uploaded" } else { "Downloaded" };
    let done = plan.files.len() - failed.len();
    let mut words = match (plan.files.as_slice(), failed) {
        (_, [one]) if plan.files.len() == 1 => return Outcome { words: one.clone(), failed: true },
        ([one], _) => format!("{verb} {}", one.name),
        ([], _) => format!("{verb} an empty folder"),
        (_, []) => format!("{verb} {done} files"),
        (all, _) => format!("{verb} {done} of {} files", all.len()),
    };
    if plan.skipped > 0 {
        words.push_str(&format!("; {} skipped (links and special files)", plan.skipped));
    }
    if let Some(first) = failed.first() {
        words.push_str(&format!(". {first}"));
        if failed.len() > 1 {
            words.push_str(&format!(", and {} more", failed.len() - 1));
        }
    }
    Outcome { words, failed: !failed.is_empty() }
}

/// A file being written beside where it goes, which it takes only once it is whole. It is
/// removed if it never does.
struct Partial {
    path: PathBuf,
    file: Option<File>,
}

impl Partial {
    fn beside(target: &Path, mode: Option<u32>) -> Result<Self, Error> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(".rustyshell-{}-{}.part", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = target.with_file_name(name);
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode.unwrap_or(0o666) | 0o600);
        #[cfg(not(unix))]
        let _ = mode;
        let file = options.open(&path)?;
        Ok(Self { path, file: Some(file) })
    }

    fn write(&mut self, at: u64, data: &[u8]) -> Result<(), Error> {
        let Some(file) = &mut self.file else { return Ok(()) };
        file.seek(SeekFrom::Start(at))?;
        Ok(file.write_all(data)?)
    }

    fn take_place(mut self, target: &Path, replace: bool) -> Result<(), Error> {
        // Windows moves no file that is open.
        self.file = None;
        if !replace && fs::symlink_metadata(target).is_ok() {
            return Err(Error::Local("a file of that name appeared meanwhile".to_owned()));
        }
        fs::rename(&self.path, target)?;
        self.path = PathBuf::new();
        Ok(())
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        self.file = None;
        if !self.path.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn download(session: &mut Session, file: &Item, bytes: &AtomicU64) -> Result<(), Error> {
    let mut partial = Partial::beside(&file.local, file.mode)?;
    let handle = session.open(&file.remote, wire::OPEN_READ, None)?;
    let result = session.read_file(&handle, file.size, |at, data| {
        partial.write(at, data)?;
        bytes.fetch_add(data.len() as u64, Ordering::Relaxed);
        Ok(())
    });
    session.leave(&handle, &result);
    result?;
    partial.take_place(&file.local, file.exists)
}

/// Writes a file on the server. One that is there keeps its owner and permissions, so it is
/// written over in place, as `scp` does.
fn upload(session: &mut Session, file: &Item, bytes: &AtomicU64) -> Result<(), Error> {
    let from = File::open(&file.local)?;
    let how = wire::OPEN_WRITE | if file.exists { wire::OPEN_TRUNCATE } else { wire::OPEN_CREATE | wire::OPEN_NEW };
    let handle = session.open(&file.remote, how, file.mode)?;
    let result = session.write_file(&handle, from, |count| {
        bytes.fetch_add(count, Ordering::Relaxed);
    });
    let incomplete = || Error::Lost(format!("The connection to the server was lost. {} is incomplete there.", file.name));
    if let Err(Error::Lost(_)) = result {
        return Err(incomplete());
    }
    // The user's wish to end the copying must not keep the half-written file from going.
    let cancel = std::mem::take(&mut session.cancel);
    let closed = session.close(&handle);
    let result = result.and(closed);
    if result.is_err() && !file.exists {
        let _ = session.remove_file(&file.remote);
    }
    session.cancel = cancel;
    match result {
        Err(Error::Lost(_)) => Err(incomplete()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_cannot_name_a_file_outside_the_folder() {
        for name in [&b""[..], b".", b"..", b"../x", b"a/b", b"/etc/passwd", b"a\0b", b"\xff"] {
            assert_eq!(local_name(name), None, "{name:?}");
        }
        assert_eq!(local_name(b"..a").as_deref(), Some("..a"));
    }

    #[test]
    fn names_windows_gives_a_meaning_are_told() {
        for name in ["con", "NUL.txt", "com1", "LPT9.log", "a:b", "a\\b", "a.", "a ", "what?", "a\nb", "aux .txt"] {
            assert!(!windows_allows(name), "{name}");
        }
        for name in ["console", "com", "com10", "a.b", ".env", "файл"] {
            assert!(windows_allows(name), "{name}");
        }
    }

    #[test]
    fn an_outcome_says_what_was_left() {
        let item = |name: &str| Item { remote: RemotePath::new("x"), local: PathBuf::new(), name: name.to_owned(), size: 0, mode: None, exists: false };
        let mut plan = Plan { files: vec![item("a")], ..Plan::default() };
        assert_eq!(outcome(&plan, &[]).words, "Downloaded a");
        assert_eq!(outcome(&plan, &["a: no".to_owned()]), Outcome { words: "a: no".to_owned(), failed: true });
        plan.files.push(item("b"));
        plan.skipped = 2;
        assert_eq!(outcome(&plan, &[]).words, "Downloaded 2 files; 2 skipped (links and special files)");
        assert_eq!(outcome(&plan, &["a: no".to_owned()]).words, "Downloaded 1 of 2 files; 2 skipped (links and special files). a: no");
    }
}

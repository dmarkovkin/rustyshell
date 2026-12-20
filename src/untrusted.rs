//! Reads files that programs in a sandbox can change at any time, from outside of it: links
//! are never followed, only small regular files are read, and nothing is opened in a way that
//! could wait forever.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

/// Opens a file without following a link at its end and without waiting on a pipe.
#[cfg(unix)]
fn open(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

#[cfg(not(unix))]
fn open(path: &Path) -> io::Result<File> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a link"));
    }
    File::open(path)
}

/// Reads a regular file of at most `limit` bytes. Links, pipes, devices and larger files give
/// `None`.
pub fn read_small(path: &Path, limit: u64) -> Option<(String, fs::Metadata)> {
    let file = open(path).ok()?;
    // The type comes from the open file, so a swap after a check cannot slip anything in.
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    let mut text = String::new();
    file.take(limit).read_to_string(&mut text).ok()?;
    Some((text, metadata))
}

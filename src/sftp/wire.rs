//! The packets of SFTP version 3, the one every OpenSSH speaks.
//!
//! What the server sends is not trusted: every length is checked against what is there.

use super::RemotePath;

pub const INIT: u8 = 1;
pub const VERSION: u8 = 2;
pub const OPEN: u8 = 3;
pub const CLOSE: u8 = 4;
pub const READ: u8 = 5;
pub const WRITE: u8 = 6;
pub const LSTAT: u8 = 7;
pub const OPENDIR: u8 = 11;
pub const READDIR: u8 = 12;
pub const REMOVE: u8 = 13;
pub const MKDIR: u8 = 14;
pub const REALPATH: u8 = 16;
pub const STAT: u8 = 17;
pub const STATUS: u8 = 101;
pub const HANDLE: u8 = 102;
pub const DATA: u8 = 103;
pub const NAME: u8 = 104;
pub const ATTRS: u8 = 105;

pub const PROTOCOL: u32 = 3;

pub const OPEN_READ: u32 = 0x01;
pub const OPEN_WRITE: u32 = 0x02;
pub const OPEN_CREATE: u32 = 0x08;
pub const OPEN_TRUNCATE: u32 = 0x10;
/// Fails when the file is there already.
pub const OPEN_NEW: u32 = 0x20;

pub const STATUS_OK: u32 = 0;
pub const STATUS_EOF: u32 = 1;
pub const STATUS_NO_FILE: u32 = 2;
pub const STATUS_DENIED: u32 = 3;

const HAS_SIZE: u32 = 0x01;
const HAS_OWNER: u32 = 0x02;
const HAS_MODE: u32 = 0x04;
const HAS_TIMES: u32 = 0x08;
const HAS_MORE: u32 = 0x8000_0000;

const KIND_MASK: u32 = 0o170_000;
const KIND_FOLDER: u32 = 0o040_000;
const KIND_FILE: u32 = 0o100_000;
const KIND_LINK: u32 = 0o120_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    Link,
    /// A pipe, a device or a socket, or a server that does not say.
    Other,
}

/// What a server tells about a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Attributes {
    pub size: u64,
    pub mode: Option<u32>,
}

impl Attributes {
    pub fn kind(&self) -> Kind {
        match self.mode.map(|mode| mode & KIND_MASK) {
            Some(KIND_FOLDER) => Kind::Folder,
            Some(KIND_FILE) => Kind::File,
            Some(KIND_LINK) => Kind::Link,
            _ => Kind::Other,
        }
    }

    /// Who may read, write and run it.
    pub fn permissions(&self) -> Option<u32> {
        self.mode.map(|mode| mode & 0o777)
    }
}

/// A packet to send: its length is filled in at the end.
pub struct Builder(Vec<u8>);

impl Builder {
    pub fn new(kind: u8) -> Self {
        Self(vec![0, 0, 0, 0, kind])
    }

    pub fn number(mut self, value: u32) -> Self {
        self.0.extend(value.to_be_bytes());
        self
    }

    pub fn long(mut self, value: u64) -> Self {
        self.0.extend(value.to_be_bytes());
        self
    }

    pub fn bytes(self, value: &[u8]) -> Self {
        let mut packet = self.number(value.len() as u32);
        packet.0.extend(value);
        packet
    }

    pub fn path(self, path: &RemotePath) -> Self {
        self.bytes(path.as_bytes())
    }

    /// The attributes of something new: its permissions, or what the server gives by itself.
    pub fn permissions(self, mode: Option<u32>) -> Self {
        match mode {
            Some(mode) => self.number(HAS_MODE).number(mode),
            None => self.number(0),
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        let length = (self.0.len() - 4) as u32;
        self.0[..4].copy_from_slice(&length.to_be_bytes());
        self.0
    }
}

/// Reads the parts of a received packet. `None` when it ends too early.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(head)
    }

    pub fn number(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn long(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let length = self.number()? as usize;
        self.take(length)
    }

    pub fn attributes(&mut self) -> Option<Attributes> {
        let flags = self.number()?;
        let mut found = Attributes::default();
        if flags & HAS_SIZE != 0 {
            found.size = self.long()?;
        }
        if flags & HAS_OWNER != 0 {
            self.long()?;
        }
        if flags & HAS_MODE != 0 {
            found.mode = Some(self.number()?);
        }
        if flags & HAS_TIMES != 0 {
            self.long()?;
        }
        if flags & HAS_MORE != 0 {
            for _ in 0..self.number()? {
                self.bytes()?;
                self.bytes()?;
            }
        }
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_starts_with_its_length() {
        let packet = Builder::new(READ).number(7).bytes(b"ab").long(1).finish();
        assert_eq!(packet, [0, 0, 0, 19, READ, 0, 0, 0, 7, 0, 0, 0, 2, b'a', b'b', 0, 0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn attributes_are_read_past_what_is_not_used() {
        let packet = Builder::new(0).number(HAS_SIZE | HAS_OWNER | HAS_MODE | HAS_TIMES | HAS_MORE).long(5).long(0).number(0o100_644).long(0);
        let packet = packet.number(1).bytes(b"name").bytes(b"value").number(42).finish();
        let mut reader = Reader(&packet[5..]);
        let found = reader.attributes().expect("attributes");
        assert_eq!((found.size, found.kind(), found.permissions()), (5, Kind::File, Some(0o644)));
        assert_eq!(reader.number(), Some(42));
    }

    #[test]
    fn a_length_past_the_end_is_refused() {
        assert_eq!(Reader(&[0xff, 0xff, 0xff, 0xff, 1]).bytes(), None);
        assert_eq!(Reader(&[0, 0, 0]).number(), None);
        // A count of extensions no packet could hold ends with the packet.
        let packet = Builder::new(0).number(HAS_MORE).number(u32::MAX).finish();
        assert_eq!(Reader(&packet[5..]).attributes(), None);
    }
}

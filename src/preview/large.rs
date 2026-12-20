//! Text files too large to hold: only an index of every few lines stays in memory, and the
//! lines in view are read from disk when they are drawn.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::load::open_regular;
use super::search::{Match, Needle};
use super::{Line, PLAIN};

/// Lines between two remembered offsets: the index of 100 million lines takes about 3 MB, and
/// reaching any line reads at most this many before it.
const STEP: usize = 256;
const CHUNK: usize = 64 * 1024;
/// Minified files can hold lines of gigabytes; only their start is read.
const MAX_LINE_BYTES: usize = 64 * 1024;
const MAX_LINE_CHARS: usize = 20_000;
/// How often a running search checks whether a newer one replaced it.
const CANCEL_CHECK: usize = 4096;

/// A line starting this far past the last remembered offset is remembered as well, so a file
/// of a few huge lines is entered at the line wanted, without reading through the ones before.
const FAR: u64 = 1024 * 1024;

#[derive(Debug)]
pub struct LargeFile {
    path: PathBuf,
    /// Lines and where they start: every `STEP`th, and each that lies `FAR` past the one before.
    checkpoints: Vec<(usize, u64)>,
    lines: usize,
    /// Grows with each search, so an older one stops.
    generation: AtomicU64,
}

/// How reading a line ended.
#[derive(PartialEq, Eq)]
enum Ended {
    Line,
    /// Nothing was left to read.
    File,
    /// The line went on past the bytes allowed for it, and its end was not looked for.
    TooLong,
}

/// Reads one line, keeping at most `keep` bytes of it and reading at most `scan`.
fn read_line_within(reader: &mut impl BufRead, out: &mut Vec<u8>, keep: usize, scan: u64) -> io::Result<Ended> {
    out.clear();
    let mut seen = 0u64;
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(if seen > 0 { Ended::Line } else { Ended::File });
        }
        let newline = buffer.iter().position(|&byte| byte == b'\n');
        let end = newline.unwrap_or(buffer.len());
        let room = keep.saturating_sub(out.len());
        out.extend_from_slice(&buffer[..end.min(room)]);
        let used = newline.map_or(end, |at| at + 1);
        reader.consume(used);
        seen += used as u64;
        if newline.is_some() {
            return Ok(Ended::Line);
        }
        if seen > scan {
            return Ok(Ended::TooLong);
        }
    }
}

/// Reads one line to its end, keeping at most `limit` bytes of it. Returns false at the end of
/// the file.
fn read_line(reader: &mut impl BufRead, out: &mut Vec<u8>, limit: usize) -> io::Result<bool> {
    Ok(read_line_within(reader, out, limit, u64::MAX)? != Ended::File)
}

/// A read line as a preview line, cut where it would not be read anyway.
fn to_line(bytes: &[u8]) -> Line {
    let text = String::from_utf8_lossy(bytes);
    let cut = text.char_indices().nth(MAX_LINE_CHARS).map(|(at, _)| at);
    let shortened = bytes.len() >= MAX_LINE_BYTES || cut.is_some();
    let mut text = cut.map_or_else(|| text.to_string(), |at| text[..at].to_owned());
    if shortened {
        text.push('…');
    }
    Line::plain(&text, PLAIN)
}

impl LargeFile {
    /// Counts the lines and remembers where some start, reading the file in chunks.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = open_regular(path)?;
        let mut buffer = vec![0; CHUNK];
        let (mut checkpoints, mut lines, mut offset, mut last) = (vec![(0, 0u64)], 0, 0u64, b'\n');
        let mut remembered = 0u64;
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            for (at, &byte) in buffer[..read].iter().enumerate() {
                if byte == b'\n' {
                    lines += 1;
                    let start = offset + at as u64 + 1;
                    if lines % STEP == 0 || start - remembered >= FAR {
                        checkpoints.push((lines, start));
                        remembered = start;
                    }
                }
            }
            last = buffer[read - 1];
            offset += read as u64;
        }
        // A last line without a line break still counts.
        if last != b'\n' {
            lines += 1;
        }
        Ok(Self { path: path.to_path_buf(), checkpoints, lines, generation: AtomicU64::new(0) })
    }

    pub fn len(&self) -> usize {
        self.lines
    }

    /// Moves the reader to the first remembered line after `line`, and returns its number.
    fn jump_past(&self, reader: &mut BufReader<File>, line: usize) -> io::Result<Option<usize>> {
        let next = self.checkpoints.partition_point(|(remembered, _)| *remembered <= line);
        let Some(&(remembered, offset)) = self.checkpoints.get(next) else { return Ok(None) };
        reader.seek(SeekFrom::Start(offset))?;
        Ok(Some(remembered))
    }

    /// Reads up to `count` lines from `first`. This runs while the view is drawn, so no line is
    /// read through past `FAR`: the one after such a line has its start remembered.
    pub fn read(&self, first: usize, count: usize) -> io::Result<Vec<Line>> {
        let checkpoint = self.checkpoints.partition_point(|(line, _)| *line <= first).saturating_sub(1);
        let (mut at, offset) = self.checkpoints[checkpoint];
        let mut reader = BufReader::with_capacity(CHUNK, open_regular(&self.path)?);
        reader.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        while at < first {
            match read_line_within(&mut reader, &mut bytes, 0, FAR)? {
                Ended::Line => at += 1,
                Ended::File => return Ok(Vec::new()),
                // Only a file that changed since it was opened has such a line here.
                Ended::TooLong => match self.jump_past(&mut reader, at)? {
                    Some(line) if line <= first => at = line,
                    _ => return Ok(Vec::new()),
                },
            }
        }
        let mut lines = Vec::with_capacity(count.min(4096));
        while lines.len() < count {
            match read_line_within(&mut reader, &mut bytes, MAX_LINE_BYTES, FAR)? {
                Ended::Line => lines.push(to_line(&bytes)),
                Ended::File => break,
                Ended::TooLong => {
                    lines.push(to_line(&bytes));
                    if self.jump_past(&mut reader, at)? != Some(at + 1) {
                        break;
                    }
                }
            }
            at += 1;
        }
        Ok(lines)
    }

    /// Starts a search, stopping any earlier one, and returns its number for [`Self::search`].
    pub fn begin_search(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Finds `query` line by line, ignoring case. `None` means a newer search replaced this one.
    pub fn search(&self, query: &str, generation: u64) -> io::Result<Option<Vec<Match>>> {
        let needle = Needle::new(query);
        let mut matches = Vec::new();
        if needle.is_empty() {
            return Ok(Some(matches));
        }
        let mut reader = BufReader::with_capacity(CHUNK, open_regular(&self.path)?);
        let mut bytes = Vec::new();
        let mut line = 0;
        while read_line(&mut reader, &mut bytes, MAX_LINE_BYTES)? {
            if line % CANCEL_CHECK == 0 && self.generation.load(Ordering::Relaxed) != generation {
                return Ok(None);
            }
            if !needle.is_absent(&bytes) && !needle.find_in_line(&to_line(&bytes), line, &mut matches) {
                break;
            }
            line += 1;
        }
        Ok(Some(matches))
    }
}

#[cfg(test)]
#[path = "large_tests.rs"]
mod tests;

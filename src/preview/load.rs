//! Reads a file for preview, on a background thread.

use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::sync::Arc;

use iced::advanced::image::Handle;
use image::{ImageReader, Limits};

use super::highlight::highlight;
use super::large::LargeFile;
use super::markdown;
use super::{Line, PLAIN};

const TEXT_LIMIT: u64 = 8 * 1024 * 1024;
const IMAGE_LIMIT: u64 = 64 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 16_384;
const MAX_DECODED_BYTES: u64 = 512 * 1024 * 1024;
/// Previews need no more detail than a large panel shows.
const PREVIEW_SIDE: u32 = 2048;
const BINARY_PROBE: usize = 8192;
const BINARY: &str = "Binary file: no preview. The arrow above opens it in its program.";
const REMOTE_BINARY: &str = "Binary file: no preview. Download it to open it.";
/// The largest file fetched from a server to be looked at.
pub const REMOTE_LIMIT: u64 = TEXT_LIMIT;
/// Minified files can be one line of megabytes, which nobody reads in a panel.
const MAX_LINE_CHARS: usize = 20_000;

#[derive(Clone)]
pub enum Content {
    Text(Arc<Vec<Line>>),
    /// A text file read from disk as it scrolls.
    Large(Arc<LargeFile>),
    Image(Handle),
    /// Why there is nothing to show.
    Notice(String),
}

impl fmt::Debug for Content {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(lines) => write!(formatter, "Text({} lines)", lines.len()),
            Self::Large(file) => write!(formatter, "Large({} lines)", file.len()),
            Self::Image(_) => write!(formatter, "Image"),
            Self::Notice(notice) => write!(formatter, "Notice({notice})"),
        }
    }
}

fn extension(path: &Path) -> String {
    path.extension().map(|value| value.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn notice(text: impl Into<String>) -> Content {
    Content::Notice(text.into())
}

fn megabytes(bytes: u64) -> u64 {
    bytes / (1024 * 1024)
}

fn shorten_long_lines(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for line in text.lines() {
        match line.char_indices().nth(MAX_LINE_CHARS) {
            Some((end, _)) => {
                output.push_str(&line[..end]);
                output.push('…');
            }
            None => output.push_str(line),
        }
        output.push('\n');
    }
    output
}

/// Opens a regular file to read. The project's programs can swap a file for a pipe after it
/// was looked at, so the kind is told from the open file, and opening never waits for a writer.
pub(super) fn open_regular(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
    }
    Ok(file)
}

fn read_limited(file: &mut File, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// A file past the limit is shown plain, a window at a time, without loading it.
fn load_large(path: &Path, mut file: File) -> Content {
    match read_limited(&mut file, BINARY_PROBE as u64) {
        Ok(start) if start.contains(&0) => return notice(BINARY),
        Ok(_) => {}
        Err(error) => return notice(format!("Cannot read the file: {error}.")),
    }
    match LargeFile::open(path) {
        Ok(file) => Content::Large(Arc::new(file)),
        Err(error) => notice(format!("Cannot read the file: {error}.")),
    }
}

fn load_text(path: &Path, mut file: File, size: u64) -> Content {
    if size > TEXT_LIMIT {
        return load_large(path, file);
    }
    let bytes = match read_limited(&mut file, TEXT_LIMIT) {
        Ok(bytes) => bytes,
        Err(error) => return notice(format!("Cannot read the file: {error}.")),
    };
    show_text(path, bytes, BINARY)
}

fn show_text(path: &Path, bytes: Vec<u8>, binary: &str) -> Content {
    if bytes[..bytes.len().min(BINARY_PROBE)].contains(&0) {
        return notice(binary);
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return notice("Not UTF-8 text.");
    };
    let text = shorten_long_lines(&text);
    let extension = extension(path);
    let lines = match extension.as_str() {
        "md" | "markdown" => markdown::render(&text),
        "" | "txt" | "log" => text.lines().map(|line| Line::plain(line, PLAIN)).collect(),
        _ => highlight(&text, &extension),
    };
    Content::Text(Arc::new(lines))
}

fn decode_image(source: impl io::BufRead + io::Seek) -> Result<Handle, String> {
    let mut reader = ImageReader::new(source)
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    // Compressed images can claim enormous sizes, so the decoder gets a budget.
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);

    let image = reader.decode().map_err(|error| error.to_string())?;
    let image = if image.width().max(image.height()) > PREVIEW_SIDE {
        image.thumbnail(PREVIEW_SIDE, PREVIEW_SIDE)
    } else {
        image
    };
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(Handle::from_rgba(width, height, rgba.into_raw()))
}

fn load_image(file: File, size: u64) -> Content {
    if size > IMAGE_LIMIT {
        return notice(format!("Too large to preview: {} MiB.", megabytes(size)));
    }
    show_image(BufReader::new(file))
}

fn show_image(source: impl io::BufRead + io::Seek) -> Content {
    match decode_image(source) {
        Ok(handle) => Content::Image(handle),
        Err(error) => notice(format!("Cannot show the image: {error}.")),
    }
}

fn is_image(path: &Path) -> bool {
    matches!(extension(path).as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")
}

/// Shows the content of a file from a server, which `name` tells the type of.
pub fn show(name: &str, bytes: Vec<u8>) -> Content {
    let path = Path::new(name);
    if is_image(path) { show_image(io::Cursor::new(bytes)) } else { show_text(path, bytes, REMOTE_BINARY) }
}

/// Reads a regular file. Pipes and devices could block forever, so they are refused.
pub fn load(path: &Path) -> Content {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => return notice(format!("Cannot read the file: {error}.")),
    };
    if !metadata.is_file() {
        return notice("Not a regular file.");
    }
    // The size and kind that count are those of the file that was opened.
    let opened = open_regular(path).and_then(|file| Ok((file.metadata()?.len(), file)));
    let (size, file) = match opened {
        Ok(opened) => opened,
        Err(error) => return notice(format!("Cannot read the file: {error}.")),
    };
    if is_image(path) { load_image(file, size) } else { load_text(path, file, size) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn file(name: &str, bytes: &[u8]) -> PathBuf {
        let path = crate::test_folder::test_folder("load").join(name);
        std::fs::write(&path, bytes).expect("write");
        path
    }

    fn expect_notice(content: Content, expected: &str) {
        match content {
            Content::Notice(text) => assert!(text.contains(expected), "{text}"),
            other => panic!("expected a notice, got {other:?}"),
        }
    }

    #[test]
    fn text_becomes_lines() {
        let Content::Text(lines) = load(&file("a.txt", b"one\ntwo\n")) else { panic!("text") };
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn markdown_is_rendered() {
        let Content::Text(lines) = load(&file("a.md", b"# Title")) else { panic!("text") };
        assert!(lines[0].pieces[0].style.bold);
    }

    #[test]
    fn binary_files_are_not_shown_as_text() {
        expect_notice(load(&file("a.bin", b"ab\0cd")), "Binary");
        expect_notice(load(&file("a.txt", &[0xff, 0xfe, 0x41])), "UTF-8");
    }

    #[test]
    fn a_file_from_a_server_shows_as_one_from_disk() {
        let Content::Text(lines) = show("a.md", b"# Title".to_vec()) else { panic!("text") };
        assert!(lines[0].pieces[0].style.bold);
        expect_notice(show("a.bin", b"ab\0cd".to_vec()), "Download it");
        expect_notice(show("a.png", b"not a png".to_vec()), "Cannot show");
    }

    #[test]
    fn devices_and_directories_are_refused() {
        expect_notice(load(&std::env::temp_dir()), "regular");
        #[cfg(unix)]
        expect_notice(load(Path::new("/dev/zero")), "regular");
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_is_refused_without_waiting_for_its_writer() {
        let path = file("pipe-holder", b"").with_file_name("pipe");
        let name = std::ffi::CString::new(path.to_string_lossy().as_bytes()).expect("path");
        // SAFETY: a valid path and mode.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(open_regular(&path).is_err());
        expect_notice(load(&path), "regular");
    }

    #[test]
    fn missing_files_report_an_error() {
        expect_notice(load(Path::new("/no/such/file")), "Cannot read");
    }

    #[test]
    fn large_text_is_shown_from_disk() {
        let line = "a line of a large log\n";
        let count = TEXT_LIMIT as usize / line.len() + 10;
        let Content::Large(large) = load(&file("big.log", line.repeat(count).as_bytes())) else { panic!("large") };
        assert_eq!(large.len(), count);
    }

    #[test]
    fn a_large_binary_file_is_refused() {
        let path = file("big.bin", b"");
        let handle = File::options().write(true).open(&path).expect("open");
        // A sparse file of zeros, which is never written out.
        handle.set_len(TEXT_LIMIT + 1).expect("grow");
        expect_notice(load(&path), "Binary");
    }

    #[test]
    fn a_minified_line_is_shortened() {
        let bytes = "x".repeat(MAX_LINE_CHARS * 3);
        let Content::Text(lines) = load(&file("a.js", bytes.as_bytes())) else { panic!("text") };
        let length: usize = lines[0].pieces.iter().map(|piece| piece.text.chars().count()).sum();
        assert_eq!(length, MAX_LINE_CHARS + 1);
    }

    #[test]
    fn images_decode_by_content() {
        let mut bytes = Vec::new();
        let picture = image::RgbaImage::from_pixel(3, 2, image::Rgba([255, 0, 0, 255]));
        picture
            .write_to(&mut io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode");
        assert!(matches!(load(&file("a.png", &bytes)), Content::Image(_)));
    }

    #[test]
    fn a_broken_image_reports_an_error() {
        expect_notice(load(&file("a.png", b"not a png")), "Cannot show");
    }

    #[test]
    fn hidden_control_characters_become_dots() {
        let Content::Text(lines) = load(&file("a.txt", b"a\x1b[2Jb")) else { panic!("text") };
        assert_eq!(lines[0].pieces[0].text, "a·[2Jb");
    }
}

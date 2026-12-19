//! Just enough HTTP/1.1 to read the Docker API's requests and pass them on.
//!
//! Requests are read strictly, as a proxy and the daemon that read the same bytes differently
//! would let a request through unseen. Bodies are passed on in this side's own framing, so the
//! daemon finds them exactly where the checks did.

use std::io::{self, BufRead, Read, Write};

/// The longest head, and the most headers, a request may have.
const MAX_HEAD: usize = 64 * 1024;
const MAX_HEADERS: usize = 100;
/// The longest line of chunked framing.
const MAX_CHUNK_LINE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    /// The request's method and target, or a response's status code and reason.
    pub first: String,
    pub second: String,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    fn count(&self, name: &str) -> usize {
        self.headers.iter().filter(|(key, _)| key.eq_ignore_ascii_case(name)).count()
    }

    /// Whether the request asks to turn the connection into a raw stream, as attaching does.
    pub fn upgrade(&self) -> Option<&str> {
        self.header("upgrade")
    }

    /// The status code of a response head.
    pub fn status(&self) -> u16 {
        self.first.parse().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Length(u64),
    Chunked,
    /// A response without either, which ends with its connection.
    UntilEnd,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Reads one line ending in CRLF, without the ending. A bare LF or CR is refused.
fn read_line(reader: &mut impl BufRead, budget: &mut usize) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    let read = reader.take(*budget as u64 + 1).read_until(b'\n', &mut line)?;
    if read == 0 {
        return Ok(None);
    }
    if read > *budget {
        return Err(invalid("The request head is too long."));
    }
    *budget -= read;
    if !line.ends_with(b"\r\n") {
        return Err(invalid("A line does not end in CRLF."));
    }
    line.truncate(line.len() - 2);
    if line.iter().any(|byte| matches!(byte, b'\r' | b'\n' | 0)) {
        return Err(invalid("A line holds a control character."));
    }
    String::from_utf8(line).map(Some).map_err(|_| invalid("A line is not UTF-8."))
}

fn is_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

/// Reads a head: a request's or a response's. `None` is a connection closed before it.
pub fn read_head(reader: &mut impl BufRead, response: bool) -> io::Result<Option<Head>> {
    let mut budget = MAX_HEAD;
    let Some(line) = read_line(reader, &mut budget)? else { return Ok(None) };
    let mut parts = line.splitn(3, ' ');
    let (first, second, third) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (first, second) = if response {
        if !first.starts_with("HTTP/1.") || second.len() != 3 || !second.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid("Not an HTTP response."));
        }
        (second.to_owned(), third.to_owned())
    } else {
        if !is_token(first) || second.is_empty() || second.contains(' ') || third != "HTTP/1.1" {
            return Err(invalid("Not an HTTP/1.1 request."));
        }
        (first.to_owned(), second.to_owned())
    };
    let mut headers = Vec::new();
    loop {
        let Some(line) = read_line(reader, &mut budget)? else { return Err(invalid("The head ends early.")) };
        if line.is_empty() {
            break;
        }
        if headers.len() == MAX_HEADERS {
            return Err(invalid("Too many headers."));
        }
        // No folded lines and no space before the colon: readers disagree on both.
        let Some((name, value)) = line.split_once(':') else { return Err(invalid("A header has no colon.")) };
        if !is_token(name) {
            return Err(invalid("A header's name is not a token."));
        }
        headers.push((name.to_owned(), value.trim_matches([' ', '\t']).to_owned()));
    }
    Ok(Some(Head { first, second, headers }))
}

/// How a request's body is framed. A request with neither length nor chunks has none.
pub fn request_framing(head: &Head) -> io::Result<Framing> {
    let lengths = head.count("content-length");
    let encodings = head.count("transfer-encoding");
    match (lengths, encodings) {
        (0, 0) => Ok(Framing::Length(0)),
        (1, 0) => length(head),
        (0, 1) if head.header("transfer-encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked")) => Ok(Framing::Chunked),
        _ => Err(invalid("The request's body is framed in a way this proxy does not take.")),
    }
}

fn length(head: &Head) -> io::Result<Framing> {
    let value = head.header("content-length").unwrap_or("");
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid("The Content-Length is not a number."));
    }
    value.parse().map(Framing::Length).map_err(|_| invalid("The Content-Length is too large."))
}

/// How a response's body is framed, for a `request_method` that got it.
pub fn response_framing(head: &Head) -> io::Result<Framing> {
    let status = head.status();
    if (100..200).contains(&status) || status == 204 || status == 304 {
        return Ok(Framing::Length(0));
    }
    if head.header("transfer-encoding").is_some_and(|value| value.to_ascii_lowercase().contains("chunked")) {
        return Ok(Framing::Chunked);
    }
    if head.count("content-length") > 0 {
        return length(head);
    }
    Ok(Framing::UntilEnd)
}

fn chunk_size(line: &str) -> io::Result<u64> {
    let size = line.split(';').next().unwrap_or("").trim_end_matches([' ', '\t']);
    if size.is_empty() || size.len() > 16 || !size.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid("A chunk's size is not a number."));
    }
    u64::from_str_radix(size, 16).map_err(|_| invalid("A chunk is too large."))
}

fn expect_crlf(reader: &mut impl Read) -> io::Result<()> {
    let mut ending = [0; 2];
    reader.read_exact(&mut ending)?;
    if &ending != b"\r\n" { Err(invalid("A chunk does not end in CRLF.")) } else { Ok(()) }
}

/// Reads chunks and hands each one's data to `each`, through to the last. Trailers are skipped.
fn read_chunks(reader: &mut impl BufRead, mut each: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let mut budget = MAX_CHUNK_LINE;
        let Some(line) = read_line(reader, &mut budget)? else { return Err(io::ErrorKind::UnexpectedEof.into()) };
        let mut left = chunk_size(&line)?;
        if left == 0 {
            loop {
                let mut budget = MAX_CHUNK_LINE;
                match read_line(reader, &mut budget)? {
                    Some(line) if line.is_empty() => return Ok(()),
                    Some(_) => {}
                    None => return Err(io::ErrorKind::UnexpectedEof.into()),
                }
            }
        }
        while left > 0 {
            let step = left.min(buffer.len() as u64) as usize;
            reader.read_exact(&mut buffer[..step])?;
            each(&buffer[..step])?;
            left -= step as u64;
        }
        expect_crlf(reader)?;
    }
}

/// Passes a body on as it comes, in `framing`. Chunks are written anew, without extensions or
/// trailers, so the reader on the other side finds the same end.
pub fn copy_body(reader: &mut impl BufRead, writer: &mut impl Write, framing: Framing) -> io::Result<()> {
    match framing {
        Framing::Length(length) => {
            let copied = io::copy(&mut reader.take(length), writer)?;
            if copied < length { Err(io::ErrorKind::UnexpectedEof.into()) } else { Ok(()) }
        }
        Framing::Chunked => {
            read_chunks(reader, |data| {
                write!(writer, "{:x}\r\n", data.len())?;
                writer.write_all(data)?;
                writer.write_all(b"\r\n")
            })?;
            writer.write_all(b"0\r\n\r\n")
        }
        Framing::UntilEnd => io::copy(reader, writer).map(|_| ()),
    }?;
    writer.flush()
}

/// Reads a whole body of at most `limit` bytes.
pub fn read_body(reader: &mut impl BufRead, framing: Framing, limit: usize) -> io::Result<Vec<u8>> {
    let too_large = || invalid(format!("The body is larger than {} KiB.", limit / 1024));
    let mut body = Vec::new();
    match framing {
        Framing::Length(length) if length > limit as u64 => return Err(too_large()),
        Framing::Length(length) => {
            body.resize(length as usize, 0);
            reader.read_exact(&mut body)?;
        }
        Framing::Chunked => read_chunks(reader, |data| {
            if body.len() + data.len() > limit {
                return Err(too_large());
            }
            body.extend_from_slice(data);
            Ok(())
        })?,
        Framing::UntilEnd => {
            reader.take(limit as u64 + 1).read_to_end(&mut body)?;
            if body.len() > limit {
                return Err(too_large());
            }
        }
    }
    Ok(body)
}

/// Writes a head. Headers named in `dropped` are left out and `added` come last.
pub fn write_head(writer: &mut impl Write, first: &str, head: &Head, dropped: &[&str], added: &[(&str, String)]) -> io::Result<()> {
    let mut text = format!("{first}\r\n");
    for (name, value) in &head.headers {
        if !dropped.iter().any(|dropped| name.eq_ignore_ascii_case(dropped)) {
            text.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    for (name, value) in added {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("\r\n");
    writer.write_all(text.as_bytes())
}

/// A whole response with a JSON body, as the daemon sends its errors: the Docker command shows
/// `message` to the user.
pub fn error_response(status: u16, message: &str) -> Vec<u8> {
    let reason = match status {
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Bad Gateway",
    };
    let body = serde_json::json!({ "message": message }).to_string();
    format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        .into_bytes()
}

/// Decodes `%XX` and, in a query, `+`. Malformed escapes are refused.
pub fn percent_decode(text: &str, plus_is_space: bool) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let hex = text.get(index + 1..index + 3)?;
                decoded.push(u8::from_str_radix(hex, 16).ok()?);
                index += 3;
            }
            b'+' if plus_is_space => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).ok()
}

/// Escapes everything but the characters a URL never needs escaped.
pub fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

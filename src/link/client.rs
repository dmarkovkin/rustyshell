//! `rustyshell-link`: what a program in a linked terminal runs to reach its links.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::ExitCode;

#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use uds_windows::UnixStream;

use super::protocol::{Reply, Request, parse};
use super::SOCKET_VARIABLE;

/// Sends one request through `socket` and returns the reply.
pub fn request(socket: &Path, request: &Request) -> Result<Reply, String> {
    let not_linked = |_| "This terminal is not linked. Link it with the chain icon on its tab.".to_owned();
    let stream = UnixStream::connect(socket).map_err(not_linked)?;
    let mut writer = stream.try_clone().map_err(|error| error.to_string())?;
    let mut line = serde_json::to_string(request).map_err(|error| error.to_string())?;
    line.push('\n');
    writer.write_all(line.as_bytes()).map_err(|error| error.to_string())?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).map_err(|error| error.to_string())?;
    serde_json::from_str(answer.trim()).map_err(|_| "The link closed.".to_owned())
}

pub fn run(arguments: &[String]) -> ExitCode {
    let request = match parse(arguments) {
        Ok(request) => request,
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };
    let Some(socket) = std::env::var_os(SOCKET_VARIABLE) else {
        eprintln!("rustyshell-link works inside rustyshell terminals only.");
        return ExitCode::FAILURE;
    };
    match self::request(Path::new(&socket), &request) {
        Ok(reply) if reply.ok => {
            if !reply.text.is_empty() {
                println!("{}", reply.text);
            }
            ExitCode::SUCCESS
        }
        Ok(reply) => {
            eprintln!("{}", reply.text);
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

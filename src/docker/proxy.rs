//! The socket a sandbox sees as Docker's, and the connection to the real one behind it.
//!
//! Each connection carries one request, checked by [`rules`](super::rules), and is closed after
//! its answer, so a second request cannot follow unseen. Attaching to a container turns the
//! connection into a raw stream once the daemon agrees, which is no longer HTTP.

use std::io::{self, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::http::{self, Framing, Head};
use super::rules::{self, Daemon, MAX_BODY, Scope};

/// Connections one sandbox may hold open; `docker compose` opens several at once, and each
/// follows a log or an attached container for as long as it runs.
const MAX_CONNECTIONS: usize = 64;
/// How long a new connection may take to send its request.
const HEAD_TIMEOUT: Duration = Duration::from_secs(60);
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);
/// The largest answer read for a check.
const MAX_ANSWER: usize = 16 * 1024 * 1024;
/// What a raw stream may be after an upgrade: attaching, `docker exec` and BuildKit's session.
const UPGRADES: [&str; 3] = ["tcp", "h2c", "websocket"];

/// The daemon's socket: the one `DOCKER_HOST` names, the system's, or a rootless one.
#[derive(Debug, Clone, Default)]
pub struct DaemonSocket {
    /// Set by tests; otherwise the socket is found at each connection, so a daemon started
    /// later is found.
    pub fixed: Option<PathBuf>,
}

impl DaemonSocket {
    pub fn path(&self) -> Result<PathBuf, String> {
        if let Some(path) = &self.fixed {
            return Ok(path.clone());
        }
        if let Some(host) = std::env::var("DOCKER_HOST").ok().filter(|host| !host.is_empty()) {
            return match host.strip_prefix("unix://") {
                Some(path) => Ok(PathBuf::from(path)),
                None => Err(format!("rustyshell reaches Docker only through a local socket, and DOCKER_HOST is {host}.")),
            };
        }
        let rootless = std::env::var_os("XDG_RUNTIME_DIR").map(|folder| PathBuf::from(folder).join("docker.sock"));
        let places: Vec<PathBuf> = [Some(PathBuf::from("/var/run/docker.sock")), rootless].into_iter().flatten().collect();
        places.iter().find(|path| path.exists()).cloned().ok_or_else(|| {
            let looked: Vec<String> = places.iter().map(|path| path.display().to_string()).collect();
            format!("Docker is not running: there is no socket at {}.", looked.join(" or "))
        })
    }

    fn connect(&self) -> Result<UnixStream, String> {
        let path = self.path()?;
        UnixStream::connect(&path).map_err(|error| format!("Cannot reach Docker at {}: {error}", path.display()))
    }
}

impl Daemon for DaemonSocket {
    fn call(&self, method: &str, path: &str, body: Option<&[u8]>) -> Result<(u16, Vec<u8>), String> {
        let describe = |error: io::Error| format!("Docker did not answer: {error}");
        let mut stream = self.connect()?;
        let body = body.unwrap_or_default();
        let head = format!("{method} {path} HTTP/1.1\r\nHost: docker\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
        stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body)).map_err(describe)?;
        let mut reader = BufReader::new(stream);
        let head = http::read_head(&mut reader, true).map_err(describe)?.ok_or("Docker closed the connection.")?;
        let framing = http::response_framing(&head).map_err(describe)?;
        let body = http::read_body(&mut reader, framing, MAX_ANSWER).map_err(describe)?;
        Ok((head.status(), body))
    }
}

/// One counted connection, until its thread ends.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A listening proxy. Dropping it stops taking connections and removes the socket; open ones
/// finish what they carry.
pub struct Proxy {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Proxy {
    pub fn start(socket: &Path, scope: Scope, daemon: DaemonSocket) -> io::Result<Self> {
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, scope, daemon) = (stop.clone(), Arc::new(scope), Arc::new(daemon));
        let open = Arc::new(AtomicUsize::new(0));
        let accept = move || {
            loop {
                let accepted = listener.accept();
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                let Ok((stream, _)) = accepted else {
                    std::thread::sleep(ACCEPT_PAUSE);
                    continue;
                };
                let slot = Slot(open.clone());
                if open.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
                    continue;
                }
                let (scope, daemon) = (scope.clone(), daemon.clone());
                let _ = std::thread::Builder::new().spawn(move || {
                    let _slot = slot;
                    serve(stream, &scope, &daemon);
                });
            }
        };
        std::thread::Builder::new().spawn(accept)?;
        Ok(Self { socket: socket.to_path_buf(), stop })
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // The listener notices the stop with the next connection.
        let _ = UnixStream::connect(&self.socket);
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn answer(client: &mut UnixStream, status: u16, message: &str) {
    let _ = client.write_all(&http::error_response(status, message));
    let _ = client.shutdown(Shutdown::Both);
}

fn serve(mut client: UnixStream, scope: &Scope, daemon: &DaemonSocket) {
    if client.set_read_timeout(Some(HEAD_TIMEOUT)).is_err() {
        return;
    }
    let Ok(reading) = client.try_clone() else { return };
    let mut reader = BufReader::new(reading);
    let head = match http::read_head(&mut reader, false) {
        Ok(Some(head)) => head,
        Ok(None) => return,
        Err(error) => return answer(&mut client, 400, &format!("rustyshell: {error}")),
    };
    let framing = match http::request_framing(&head) {
        Ok(framing) => framing,
        Err(error) => return answer(&mut client, 400, &format!("rustyshell: {error}")),
    };
    if let Some(upgrade) = head.upgrade().filter(|upgrade| !UPGRADES.iter().any(|known| upgrade.eq_ignore_ascii_case(known))) {
        return answer(&mut client, 400, &format!("rustyshell: The connection cannot become {upgrade}."));
    }
    let (method, target) = (head.first.as_str(), head.second.as_str());
    let body = if rules::inspects_body(method, target) {
        if head.header("expect").is_some_and(|expect| expect.eq_ignore_ascii_case("100-continue")) {
            let _ = client.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        match http::read_body(&mut reader, framing, MAX_BODY) {
            Ok(body) => Some(body),
            Err(error) => return answer(&mut client, 400, &format!("rustyshell: {error}")),
        }
    } else {
        None
    };
    let reviewed = match rules::review(method, target, body.as_deref(), scope, daemon) {
        Ok(reviewed) => reviewed,
        Err(refusal) => return answer(&mut client, refusal.status, &refusal.message),
    };
    let mut upstream = match daemon.connect() {
        Ok(upstream) => upstream,
        Err(error) => return answer(&mut client, 502, &error),
    };
    // Logs and attached containers stay silent for as long as they like.
    let _ = client.set_read_timeout(None);
    let _ = forward(&mut client, reader, &mut upstream, &head, framing, reviewed);
    let _ = client.shutdown(Shutdown::Both);
    let _ = upstream.shutdown(Shutdown::Both);
}

fn forward(client: &mut UnixStream, mut reader: BufReader<UnixStream>, upstream: &mut UnixStream, head: &Head, framing: Framing, reviewed: rules::Reviewed) -> io::Result<()> {
    let first = format!("{} {} HTTP/1.1", head.first, reviewed.target);
    let upgrade = head.upgrade().is_some();
    let mut dropped = vec!["connection", "keep-alive", "proxy-connection"];
    let mut added = vec![("Connection", if upgrade { "Upgrade" } else { "close" }.to_owned())];
    if let Some(body) = &reviewed.body {
        dropped.extend(["content-length", "transfer-encoding", "expect"]);
        added.push(("Content-Length", body.len().to_string()));
    }
    http::write_head(upstream, &first, head, &dropped, &added)?;

    if upgrade {
        match &reviewed.body {
            Some(body) => upstream.write_all(body)?,
            None => http::copy_body(&mut reader, upstream, framing)?,
        }
        let mut answers = BufReader::new(upstream.try_clone()?);
        let Some(answer) = http::read_head(&mut answers, true)? else { return Ok(()) };
        http::write_head(client, &format!("HTTP/1.1 {} {}", answer.first, answer.second), &answer, &[], &[])?;
        if answer.status() != 101 {
            // The daemon declined, and the connection would stay open for more requests.
            return http::copy_body(&mut answers, client, http::response_framing(&answer)?);
        }
        // From here on the connection is the container's input and output.
        let mut input = upstream.try_clone()?;
        std::thread::spawn(move || {
            let _ = io::copy(&mut reader, &mut input);
            let _ = input.shutdown(Shutdown::Write);
        });
        io::copy(&mut answers, client)?;
        return Ok(());
    }

    match reviewed.body {
        Some(body) => upstream.write_all(&body)?,
        // A build's context or a loaded image: sent while the answer already streams back.
        None if framing != Framing::Length(0) => {
            let mut sending = upstream.try_clone()?;
            std::thread::spawn(move || {
                let _ = http::copy_body(&mut reader, &mut sending, framing);
            });
        }
        None => {}
    }
    // The daemon closes the connection after its answer, as the request asked.
    io::copy(upstream, client)?;
    Ok(())
}

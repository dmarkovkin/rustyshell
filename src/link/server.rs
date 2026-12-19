//! Answers the requests that come through a linked terminal's socket.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{MutexGuard, mpsc};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

use super::protocol::{MAX_APPROVAL_TEXT, MAX_LINES, MAX_REQUEST, MAX_TEXT, MAX_WAIT, Reply, Request};
use super::{Approval, Hub, INBOX_LIMIT, LinkEvent, Pending, Rights, State, brief, ordered};
use crate::terminal::TerminalId;
use crate::terminal::handle::TerminalHandle;

/// How long a failed accept waits before the next, so a lasting failure does not spin.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(300);
const WAIT_STEP: Duration = Duration::from_millis(200);
/// Connections one terminal may hold open; each has a thread, and a long `wait` keeps one.
const MAX_CONNECTIONS: usize = 16;
/// How long an open connection may stay silent between requests.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Requests to type one terminal may have waiting for the user.
const MAX_PENDING: usize = 3;

/// One of a socket's connections, counted until its thread ends or never starts.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Opens the socket and answers it on a thread of its own until `stop` is set and [`wake`] called.
pub fn listen(hub: Hub, caller: TerminalId, socket: &Path, stop: Arc<AtomicBool>) -> io::Result<()> {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket)?;
    let open = Arc::new(AtomicUsize::new(0));
    let accept = move || {
        loop {
            let accepted = listener.accept();
            if stop.load(Ordering::Acquire) {
                break;
            }
            let Ok((stream, _)) = accepted else {
                std::thread::sleep(ACCEPT_PAUSE);
                continue;
            };
            let slot = Slot(open.clone());
            // Past the limit the connection is dropped, which the caller sees as a closed link.
            if open.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
                continue;
            }
            let hub = hub.clone();
            // A thread that cannot start drops the connection and its slot.
            let _ = std::thread::Builder::new().spawn(move || {
                let _slot = slot;
                serve(&hub, caller, stream);
            });
        }
    };
    std::thread::Builder::new().spawn(accept).map(|_| ())
}

/// Lets a listener whose `stop` was set notice it: its wait for a connection ends with this one.
pub fn wake(socket: &Path) {
    let _ = UnixStream::connect(socket);
}

fn serve(hub: &Hub, caller: TerminalId, stream: UnixStream) {
    if stream.set_nonblocking(false).is_err() || stream.set_read_timeout(Some(READ_TIMEOUT)).is_err() {
        return;
    }
    let Ok(mut writer) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream.take(MAX_REQUEST));
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|read| read > 0) {
        let reply = match serde_json::from_str::<Request>(line.trim()) {
            Ok(request) => hub.handle(caller, request),
            Err(error) => Reply::error(format!("Not a request: {error}.")),
        };
        let Ok(mut text) = serde_json::to_string(&reply) else { return };
        text.push('\n');
        if writer.write_all(text.as_bytes()).is_err() {
            return;
        }
        line.clear();
    }
}

fn too_long(limit: usize) -> Reply {
    Reply::error(format!("The text is longer than {} KiB. Send it in parts.", limit / 1024))
}

impl Hub {
    /// Answers one request from `caller`. Membership is checked on each, so unlinking cuts an
    /// open connection off at once.
    pub(super) fn handle(&self, caller: TerminalId, request: Request) -> Reply {
        let mut state = self.lock();
        let Some(me) = state.members.get(&caller) else { return Reply::error("This terminal is not linked.") };
        let my_name = me.name.clone();
        // Only the caller itself and terminals linked with it can be reached; a link is not
        // passed on.
        let target = |name: &str| {
            state.members.iter().find(|(id, member)| member.name == name && (**id == caller || state.linked(caller, **id))).map(|(id, _)| *id)
        };
        let unknown = |name: &str| Reply::error(format!("No terminal named {name} is linked with this one. See `rustyshell-link list`."));
        match request {
            Request::List => {
                let mut reachable = state.peer_ids(caller);
                reachable.push(caller);
                let mut members: Vec<_> = reachable.iter().filter_map(|id| state.members.get(id)).collect();
                members.sort_by(|a, b| a.name.cmp(&b.name));
                let lines: Vec<String> = members
                    .iter()
                    .map(|member| {
                        let me = if member.name == my_name { "  (you)" } else { "" };
                        let state = if member.handle.is_busy() { "working" } else { "idle" };
                        format!("{}\t{}\t{}\t{}{me}", member.name, member.reach.label(), member.rights.label(), state)
                    })
                    .collect();
                Reply::ok(lines.join("\n"))
            }
            Request::Read { name, lines } => {
                let Some(id) = target(&name) else { return unknown(&name) };
                let handle = state.members[&id].handle.clone();
                drop(state);
                Reply::ok(handle.text(lines.min(MAX_LINES)))
            }
            Request::Send { name, text, enter } => {
                let Some(id) = target(&name) else { return unknown(&name) };
                if text.len() > MAX_TEXT {
                    return too_long(MAX_TEXT);
                }
                let member = &state.members[&id];
                let handle = member.handle.clone();
                match member.rights {
                    Rights::Read => Reply::error(format!("{name} can be read, not typed into.")),
                    Rights::Type => {
                        state.journal_push(format!("{my_name} typed into {name}: {}", brief(&text, enter)));
                        drop(state);
                        let _ = self.events.unbounded_send(LinkEvent::Changed);
                        handle.type_text(&text, enter);
                        Reply::ok("")
                    }
                    Rights::Ask => self.ask(state, Approval { id: 0, from: my_name, to: name, text, enter }, (caller, id), &handle),
                }
            }
            Request::Wait { name, seconds } => {
                let Some(id) = target(&name) else { return unknown(&name) };
                let handle = state.members[&id].handle.clone();
                drop(state);
                // The limits are the server's: a caller can write to the socket without the command.
                let deadline = Instant::now() + Duration::from_secs(seconds.min(MAX_WAIT));
                while handle.is_busy() {
                    if Instant::now() >= deadline {
                        return Reply::error(format!("{name} is still working."));
                    }
                    std::thread::sleep(WAIT_STEP);
                }
                Reply::ok("")
            }
            Request::Msg { name, text } => {
                let Some(id) = target(&name) else { return unknown(&name) };
                if text.len() > MAX_TEXT {
                    return too_long(MAX_TEXT);
                }
                let inbox = &mut state.members.get_mut(&id).expect("member").inbox;
                if inbox.len() == INBOX_LIMIT {
                    inbox.pop_front();
                }
                inbox.push_back((my_name.clone(), text));
                state.journal_push(format!("{my_name} left a message for {name}"));
                drop(state);
                let _ = self.events.unbounded_send(LinkEvent::Changed);
                Reply::ok("")
            }
            Request::Inbox => {
                let inbox = std::mem::take(&mut state.members.get_mut(&caller).expect("member").inbox);
                Reply::ok(inbox.into_iter().map(|(from, text)| format!("{from}: {text}")).collect::<Vec<_>>().join("\n"))
            }
        }
    }

    /// Shows the request to the user and types only if they allow it.
    fn ask(&self, mut state: MutexGuard<'_, State>, mut approval: Approval, pair: (TerminalId, TerminalId), handle: &TerminalHandle) -> Reply {
        let (caller, target) = pair;
        if approval.text.len() > MAX_APPROVAL_TEXT {
            return Reply::error(format!(
                "{} is typed into after the user's approval, and nobody reads more than {} KiB. Send it in parts.",
                approval.to,
                MAX_APPROVAL_TEXT / 1024
            ));
        }
        if state.approvals.values().filter(|pending| pending.caller == caller).count() >= MAX_PENDING {
            return Reply::error("The user has yet to answer your earlier requests.");
        }
        state.next_approval += 1;
        approval.id = state.next_approval;
        let (answer, decision) = mpsc::channel();
        state.approvals.insert(approval.id, Pending { caller, target, answer });
        drop(state);
        let (id, to, text, enter) = (approval.id, approval.to.clone(), approval.text.clone(), approval.enter);
        let entry = format!("{} typed into {to}: {}", approval.from, brief(&text, enter));
        if self.events.unbounded_send(LinkEvent::Approval(approval)).is_err() {
            self.lock().approvals.remove(&id);
            return Reply::error("Nobody can approve this now.");
        }
        // No answer in time, or the link going meanwhile, is a refusal.
        let allowed = decision.recv_timeout(APPROVAL_TIMEOUT).unwrap_or(false);
        let mut state = self.lock();
        state.approvals.remove(&id);
        let linked = state.links.contains(&ordered(caller, target));
        state.journal_push(if allowed && linked { entry.clone() } else { format!("refused: {entry}") });
        drop(state);
        // The window stops showing a request nobody answered.
        let _ = self.events.unbounded_send(LinkEvent::Settled(id));
        let _ = self.events.unbounded_send(LinkEvent::Changed);
        if !allowed || !linked {
            return Reply::error(format!("The user did not let you type into {to}."));
        }
        handle.type_text(&text, enter);
        Reply::ok("")
    }
}

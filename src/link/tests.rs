use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering as Counter};
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc::{UnboundedReceiver, unbounded};

use super::client::request;
use super::protocol::{Reply, Request};
use super::*;
use crate::terminal::{Launch, Terminal};

static NEXT: AtomicU32 = AtomicU32::new(0);

struct Scene {
    hub: Hub,
    events: UnboundedReceiver<LinkEvent>,
    terminals: Vec<Terminal>,
    handles: HashMap<TerminalId, TerminalHandle>,
}

fn scene() -> Scene {
    let unique = NEXT.fetch_add(1, Counter::Relaxed);
    let folder = std::env::temp_dir().join(format!("rustyshell-links-{}-{unique}", std::process::id()));
    let (sender, events) = unbounded();
    Scene { hub: Hub::new(folder, sender), events, terminals: Vec::new(), handles: HashMap::new() }
}

impl Scene {
    /// Starts `cat` in a terminal, which shows whatever is typed into it.
    fn terminal(&mut self, id: TerminalId) -> TerminalHandle {
        let program = (crate::git::script_shell(), vec!["-c".to_owned(), "cat".to_owned()]);
        let launch = Launch { program: Some(program), directory: None, env: Vec::new() };
        let (sender, _events) = unbounded();
        let terminal = Terminal::spawn(id, launch, sender).expect("terminal");
        let handle = terminal.handle();
        self.terminals.push(terminal);
        self.hub.prepare(id).expect("folder");
        handle
    }

    /// Starts terminals `first` and `second` as needed and links them.
    fn link(&mut self, first: (TerminalId, &str), second: (TerminalId, &str)) {
        let peer = |scene: &mut Self, (id, name): (TerminalId, &str)| {
            let handle = scene.handles.get(&id).cloned().unwrap_or_else(|| {
                let handle = scene.terminal(id);
                scene.handles.insert(id, handle.clone());
                handle
            });
            Peer { id, label: name.to_owned(), reach: Reach::Sandbox, handle }
        };
        let (first, second) = (peer(self, first), peer(self, second));
        self.hub.connect(first, second).expect("link");
    }

    fn ask(&self, from: TerminalId, request: &Request) -> Reply {
        super::client::request(&self.hub.socket(from), request).expect("reply")
    }

    fn screen(&self, index: usize) -> String {
        self.terminals[index].handle().text(0)
    }

    fn wait_for_screen(&self, index: usize, text: &str) {
        let started = Instant::now();
        while !self.screen(index).contains(text) {
            assert!(started.elapsed() < Duration::from_secs(10), "missing {text:?} in {:?}", self.screen(index));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn next_approval(&mut self) -> Approval {
        let started = Instant::now();
        loop {
            if let Ok(LinkEvent::Approval(approval)) = self.events.try_recv() {
                return approval;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "no approval asked");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn send(name: &str, text: &str) -> Request {
    Request::Send { name: name.to_owned(), text: text.to_owned(), enter: true }
}

#[test]
fn an_unlinked_terminal_has_nothing_to_connect_to() {
    let mut scene = scene();
    scene.terminal(1);
    assert!(request(&scene.hub.socket(1), &Request::List).is_err());
}

#[test]
fn members_see_each_other_and_type_where_allowed() {
    let mut scene = scene();
    scene.link((1, "Agent One"), (2, "ssh prod"));
    scene.hub.set_rights(2, Rights::Read);
    let list = scene.ask(1, &Request::List);
    assert!(list.ok && list.text.contains("agent-one") && list.text.contains("ssh-prod"), "{list:?}");
    assert!(list.text.contains("(you)"));

    let refused = scene.ask(1, &send("ssh-prod", "rm -rf /"));
    assert!(!refused.ok, "read-only terminals take no input");
    let typed = scene.ask(2, &send("agent-one", "hello-from-two"));
    assert!(typed.ok, "{typed:?}");
    scene.wait_for_screen(0, "hello-from-two");
    let read = scene.ask(2, &Request::Read { name: "agent-one".to_owned(), lines: 10 });
    assert!(read.text.contains("hello-from-two"), "{read:?}");
    assert!(scene.hub.journal().iter().any(|line| line.contains("ssh-prod typed into agent-one")));
}

#[test]
fn a_link_is_not_passed_on() {
    let mut scene = scene();
    scene.link((1, "one"), (2, "two"));
    scene.link((2, "two"), (3, "three"));
    // One reaches two, two reaches both, and one does not reach three through two.
    assert!(!scene.ask(1, &Request::List).text.contains("three"));
    assert!(!scene.ask(1, &Request::Read { name: "three".to_owned(), lines: 1 }).ok);
    assert!(!scene.ask(1, &send("three", "x")).ok);
    let list = scene.ask(2, &Request::List).text;
    assert!(list.contains("one") && list.contains("three"), "{list}");
}

#[test]
fn a_terminal_without_links_loses_its_socket() {
    let mut scene = scene();
    scene.link((1, "one"), (2, "two"));
    scene.link((1, "one"), (3, "three"));
    scene.hub.disconnect(1, 2);
    assert!(!scene.hub.socket(2).exists(), "two has no link left");
    assert!(scene.hub.socket(1).exists(), "one is still linked with three");
    assert!(!scene.ask(1, &Request::List).text.contains("two"));
    scene.hub.remove(3);
    assert!(!scene.hub.socket(1).exists(), "closing three took one's last link");
}

#[test]
fn typing_that_needs_approval_waits_for_the_user() {
    let mut scene = scene();
    scene.link((1, "agent"), (2, "ssh"));
    scene.hub.set_rights(2, Rights::Ask);
    let socket = scene.hub.socket(1);
    let allowed = std::thread::spawn(move || request(&socket, &send("ssh", "allowed-text")));
    let approval = scene.next_approval();
    assert_eq!((approval.from.as_str(), approval.to.as_str(), approval.text.as_str()), ("agent", "ssh", "allowed-text"));
    scene.hub.decide(approval.id, true);
    assert!(allowed.join().expect("thread").expect("reply").ok);
    scene.wait_for_screen(1, "allowed-text");

    let socket = scene.hub.socket(1);
    let refused = std::thread::spawn(move || request(&socket, &send("ssh", "refused-text")));
    let approval = scene.next_approval();
    scene.hub.decide(approval.id, false);
    assert!(!refused.join().expect("thread").expect("reply").ok);
    std::thread::sleep(Duration::from_millis(200));
    assert!(!scene.screen(1).contains("refused-text"));
}

#[test]
fn a_request_to_type_is_limited_and_ends_with_its_link() {
    use super::protocol::{MAX_APPROVAL_TEXT, MAX_TEXT};
    let mut scene = scene();
    scene.link((1, "agent"), (2, "ssh"));
    scene.hub.set_rights(2, Rights::Ask);
    let long = scene.ask(1, &send("ssh", &"x".repeat(MAX_APPROVAL_TEXT + 1)));
    assert!(!long.ok && long.text.contains("parts"), "{long:?}");
    assert!(!scene.ask(2, &send("agent", &"x".repeat(MAX_TEXT + 1))).ok, "even without approval a text has a limit");

    let waiting: Vec<_> = (0..3)
        .map(|_| {
            let socket = scene.hub.socket(1);
            std::thread::spawn(move || request(&socket, &send("ssh", "waits")))
        })
        .collect();
    let ids: Vec<u64> = (0..3).map(|_| scene.next_approval().id).collect();
    let fourth = scene.ask(1, &send("ssh", "one too many"));
    assert!(!fourth.ok && fourth.text.contains("earlier requests"), "{fourth:?}");

    // Unlinking refuses what waits, and tells the window to stop showing it.
    scene.hub.disconnect(1, 2);
    for thread in waiting {
        assert!(!thread.join().expect("thread").expect("reply").ok);
    }
    let mut settled = Vec::new();
    while let Ok(event) = scene.events.try_recv() {
        if let LinkEvent::Settled(id) = event {
            settled.push(id);
        }
    }
    settled.sort_unstable();
    assert_eq!(settled, ids);
}

#[test]
fn the_server_keeps_the_limits_itself() {
    use std::io::{BufRead, BufReader, Write};
    #[cfg(unix)]
    use std::os::unix::net::UnixStream;
    #[cfg(windows)]
    use uds_windows::UnixStream;

    let mut scene = scene();
    scene.link((1, "one"), (2, "two"));
    // Written straight to the socket, past the command's own checks.
    let stream = UnixStream::connect(scene.hub.socket(1)).expect("connect");
    let mut writer = stream.try_clone().expect("clone");
    let mut reader = BufReader::new(stream);
    let mut answer = String::new();
    writer.write_all(b"{\"op\":\"wait\",\"name\":\"two\",\"seconds\":18446744073709551615}\n").expect("write");
    reader.read_line(&mut answer).expect("read");
    assert!(answer.contains("\"ok\":true"), "{answer}");
    answer.clear();
    writer.write_all(b"{\"op\":\"read\",\"name\":\"two\",\"lines\":18446744073709551615}\n").expect("write");
    reader.read_line(&mut answer).expect("read");
    assert!(answer.contains("\"ok\":true"), "{answer}");
}

#[test]
fn a_text_to_approve_shows_what_it_hides() {
    assert_eq!(visible("ls\r\nrm -rf x\n"), "ls⏎\nrm -rf x⏎\n");
    assert_eq!(visible("a\u{3}b\tc\u{7f}"), "a^Cb^Ic^?");
    assert_eq!(visible("x\u{202e}y"), "x<U+202E>y");
    let line = brief(&"long ".repeat(100), true);
    assert!(line.chars().count() < 130 && line.ends_with("… ⏎"), "{line}");
    assert_eq!(brief("a\nb", false), "a⏎ b");
}

#[test]
fn messages_wait_in_the_inbox() {
    let mut scene = scene();
    scene.link((1, "one"), (2, "two"));
    assert!(scene.ask(1, &Request::Msg { name: "two".to_owned(), text: "logs are in /tmp/x".to_owned() }).ok);
    assert_eq!(scene.ask(2, &Request::Inbox).text, "one: logs are in /tmp/x");
    assert_eq!(scene.ask(2, &Request::Inbox).text, "", "reading empties the inbox");
}

#[test]
fn unlinking_cuts_an_open_connection() {
    use std::io::{BufRead, BufReader, Write};
    #[cfg(unix)]
    use std::os::unix::net::UnixStream;
    #[cfg(windows)]
    use uds_windows::UnixStream;

    let mut scene = scene();
    scene.link((1, "one"), (2, "two"));
    let stream = UnixStream::connect(scene.hub.socket(1)).expect("connect");
    let mut writer = stream.try_clone().expect("clone");
    let mut reader = BufReader::new(stream);
    let mut answer = String::new();
    writer.write_all(b"{\"op\":\"list\"}\n").expect("write");
    reader.read_line(&mut answer).expect("read");
    assert!(answer.contains("one"), "the connection works while linked: {answer}");
    scene.hub.disconnect(1, 2);
    assert!(!scene.hub.socket(1).exists(), "the socket is gone");
    answer.clear();
    writer.write_all(b"{\"op\":\"list\"}\n").expect("write");
    reader.read_line(&mut answer).expect("read");
    assert!(answer.contains("not linked"), "{answer}");
}

#[test]
fn waiting_ends_when_a_terminal_is_idle() {
    let mut scene = scene();
    scene.link((1, "one"), (2, "two"));
    let reply = scene.ask(1, &Request::Wait { name: "one".to_owned(), seconds: 5 });
    assert!(reply.ok, "{reply:?}");
}

#[test]
fn names_are_plain_and_unique() {
    assert_eq!(slug("  My Agent: #1 "), "my-agent-1");
    assert_eq!(slug("~/"), "terminal");
    let mut scene = scene();
    scene.link((1, "agent"), (2, "agent"));
    let names: Vec<String> = scene.hub.peers(1).into_iter().chain(scene.hub.member(1)).map(|member| member.name).collect();
    assert_eq!(names, ["agent-2", "agent"]);
}

#[test]
fn each_instance_keeps_its_own_folder_and_clears_ended_ones() {
    let base = std::env::temp_dir().join(format!("rustyshell-instances-{}", std::process::id()));
    let ended = base.join((u32::MAX - 7).to_string());
    std::fs::create_dir_all(&ended).expect("ended folder");
    let (sender, _events) = unbounded();
    let hub = Hub::new(base.clone(), sender);
    assert!(!ended.exists(), "the folder of an ended instance goes");
    assert!(hub.terminal_folder(1).starts_with(base.join(std::process::id().to_string())));
}

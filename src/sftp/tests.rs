//! The session against the system's own `sftp-server`, and against servers that lie.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use super::channel::{Channel, Opener, Ways};
use super::transfer::{Outcome, Plan, Progress, Request, plan, run};
use super::*;
use crate::test_folder::test_folder;

/// OpenSSH's file server, which talks over its input and output. Without one, as on a system
/// with no SSH server, the tests that need it say so and pass.
pub fn server() -> Option<PathBuf> {
    let known = ["/usr/lib/ssh/sftp-server", "/usr/lib/openssh/sftp-server", "/usr/libexec/openssh/sftp-server", "/usr/libexec/sftp-server", "C:\\Windows\\System32\\OpenSSH\\sftp-server.exe"];
    let found = known.iter().map(PathBuf::from).find(|path| path.is_file());
    if found.is_none() {
        eprintln!("no sftp-server here: not tested");
    }
    found
}

fn session() -> Option<Session> {
    let command = crate::background::command(server()?);
    Some(Session::start(command, SILENCE, Arc::default()).expect("session"))
}

/// A path here as the server on this computer names it.
fn remote(path: &Path) -> RemotePath {
    let path = path.display().to_string();
    RemotePath::new(if cfg!(windows) { format!("/{}", path.replace('\\', "/")) } else { path })
}

fn go(session: &mut Session, request: &Request) -> Result<Outcome, Error> {
    let progress = Progress::default();
    let plan = plan(session, request, &progress.cancel)?;
    let outcome = run(session, &plan, &progress)?;
    if !outcome.failed {
        assert_eq!(progress.bytes.load(Ordering::Relaxed), plan.total());
    }
    Ok(outcome)
}

fn noise(length: usize) -> Vec<u8> {
    let mut state = 1u32;
    std::iter::repeat_with(|| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    })
    .take(length)
    .collect()
}

#[test]
fn paths_split_as_on_unix() {
    let path = |text: &str| RemotePath::new(text);
    assert_eq!(path("/a/b").name(), b"b");
    assert_eq!(path("/a/b/").parent(), Some(path("/a")));
    assert_eq!(path("/a").parent(), Some(path("/")));
    assert_eq!(path("/").parent(), None);
    assert_eq!(path("/").name(), b"/");
    assert_eq!(path("/").join(b"a"), path("/a"));
    assert_eq!(path("").parent(), None);
}

#[test]
fn a_folder_goes_there_and_back_unchanged() {
    let Some(mut session) = session() else { return };
    let root = test_folder("sftp-round");
    let source = root.join("project");
    std::fs::create_dir_all(source.join("deep/empty")).expect("folders");
    // Over the size of one request, of all requests under way, and none at all.
    let files = [("empty.txt", 0), ("small.txt", 10), ("exact.bin", 32 * 1024), ("deep/big.bin", 5 * 1024 * 1024 + 7)];
    for (name, length) in files {
        std::fs::write(source.join(name), noise(length)).expect("file");
    }
    let there = root.join("there");
    let back = root.join("back");
    std::fs::create_dir_all(&there).expect("folder");
    std::fs::create_dir_all(&back).expect("folder");
    let outcome = go(&mut session, &Request::Upload { from: vec![source.clone()], to: remote(&there) }).expect("upload");
    assert_eq!(outcome, Outcome { words: "Uploaded 4 files".to_owned(), failed: false });
    let outcome = go(&mut session, &Request::Download { from: remote(&there.join("project")), to: back.clone() }).expect("download");
    assert_eq!(outcome, Outcome { words: "Downloaded 4 files".to_owned(), failed: false });
    for (name, length) in files {
        assert!(std::fs::read(back.join("project").join(name)).expect("file") == noise(length), "{name}");
    }
    assert!(back.join("project/deep/empty").is_dir());
    let left = std::fs::read_dir(back.join("project")).expect("folder").flatten().filter(|entry| entry.file_name().to_string_lossy().ends_with(".part"));
    assert_eq!(left.count(), 0);
}

#[test]
fn what_is_there_is_counted_and_replaced_only_when_asked() {
    let Some(mut session) = session() else { return };
    let root = test_folder("sftp-exists");
    let (here, there) = (root.join("here"), root.join("there"));
    std::fs::create_dir_all(&here).expect("folder");
    std::fs::create_dir_all(&there).expect("folder");
    for name in ["a", "b"] {
        std::fs::write(here.join(name), "new").expect("file");
    }
    std::fs::write(there.join("a"), "old and longer").expect("file");
    let request = Request::Upload { from: vec![here.join("a"), here.join("b")], to: remote(&there) };
    let progress = Progress::default();
    let found = plan(&mut session, &request, &progress.cancel).expect("plan");
    assert_eq!((found.count(), found.existing(), found.first_existing()), (2, 1, Some("a")));
    run(&mut session, &found.clone().without_existing(), &progress).expect("run");
    assert_eq!(std::fs::read(there.join("a")).expect("a"), b"old and longer");
    assert_eq!(std::fs::read(there.join("b")).expect("b"), b"new");
    run(&mut session, &found, &progress).expect("run");
    assert_eq!(std::fs::read(there.join("a")).expect("a"), b"new", "nothing of the longer one is left");

    let request = Request::Download { from: remote(&there.join("a")), to: here.clone() };
    let found = plan(&mut session, &request, &progress.cancel).expect("plan");
    assert_eq!(found.existing(), 1);
    std::fs::remove_file(here.join("a")).expect("remove");
    let found = plan(&mut session, &request, &progress.cancel).expect("plan");
    std::fs::write(here.join("a"), "made meanwhile").expect("file");
    assert!(run(&mut session, &found, &progress).expect("run").failed, "a file that appeared since is kept");
    assert_eq!(std::fs::read(here.join("a")).expect("a"), b"made meanwhile");
}

#[test]
fn a_folder_and_a_file_of_one_name_are_told() {
    let Some(mut session) = session() else { return };
    let root = test_folder("sftp-way");
    std::fs::create_dir_all(root.join("there/x")).expect("folder");
    std::fs::write(root.join("x"), "file").expect("file");
    let request = Request::Upload { from: vec![root.join("x")], to: remote(&root.join("there")) };
    assert!(matches!(go(&mut session, &request), Err(Error::Local(words)) if words.contains("in the way")));
    let request = Request::Download { from: remote(&root.join("there/x")), to: root.clone() };
    assert!(matches!(go(&mut session, &request), Err(Error::Local(words)) if words.contains("in the way")));
}

#[cfg(unix)]
#[test]
fn links_inside_are_shown_but_not_copied() {
    let Some(mut session) = session() else { return };
    let root = test_folder("sftp-links");
    let folder = root.join("folder");
    std::fs::create_dir_all(folder.join("real")).expect("folder");
    std::fs::write(root.join("secret"), "secret").expect("file");
    std::os::unix::fs::symlink(root.join("secret"), folder.join("link")).expect("link");
    std::os::unix::fs::symlink(folder.join("real"), folder.join("to-folder")).expect("link");
    std::os::unix::fs::symlink("nowhere", folder.join("broken")).expect("link");
    let listing = session.list(&remote(&folder)).expect("list");
    let kind = |name: &str| listing.entries.iter().find(|entry| entry.name == name.as_bytes()).map(|entry| (entry.link, entry.attributes.kind()));
    assert_eq!(kind("link"), Some((true, Kind::File)));
    assert_eq!(kind("to-folder"), Some((true, Kind::Folder)));
    assert_eq!(kind("broken"), Some((true, Kind::Link)));
    for request in [
        Request::Download { from: remote(&folder), to: test_folder("sftp-links-down") },
        Request::Upload { from: vec![folder.clone()], to: remote(&test_folder("sftp-links-up")) },
    ] {
        let found = plan(&mut session, &request, &AtomicBool::new(false)).expect("plan");
        assert_eq!(found.count(), 0, "{request:?}");
        assert!(run(&mut session, &found, &Progress::default()).expect("run").words.contains("3 skipped"));
    }
    // The chosen one itself is followed.
    let to = test_folder("sftp-links-one");
    go(&mut session, &Request::Download { from: remote(&folder.join("link")), to: to.clone() }).expect("download");
    assert_eq!(std::fs::read(to.join("link")).expect("file"), b"secret");
}

#[cfg(unix)]
#[test]
fn permissions_come_along_and_stay_on_what_is_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let Some(mut session) = session() else { return };
    let root = test_folder("sftp-mode");
    std::fs::create_dir_all(root.join("there")).expect("folder");
    let script = root.join("run.sh");
    std::fs::write(&script, "#!/bin/sh\n").expect("file");
    let set = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("mode");
    let mode = |path: &Path| std::fs::metadata(path).expect("file").permissions().mode() & 0o777;
    set(&script, 0o700);
    let upload = Request::Upload { from: vec![script], to: remote(&root.join("there")) };
    go(&mut session, &upload).expect("upload");
    let there = root.join("there/run.sh");
    assert_eq!(mode(&there), 0o700);
    set(&there, 0o640);
    go(&mut session, &upload).expect("again");
    assert_eq!(mode(&there), 0o640);
}

#[test]
fn refusals_name_the_reason_and_leave_the_session_usable() {
    let Some(mut session) = session() else { return };
    let root = test_folder("sftp-refused");
    let missing = remote(&root.join("missing"));
    let error = session.list(&missing).expect_err("missing");
    assert_eq!(error.to_string(), "it is not there");
    assert!(!error.ends_session());
    assert_eq!(session.look_if_there(&missing), Ok(None));
    std::fs::write(root.join("file"), "0123456789").expect("file");
    assert_eq!(session.read_start(&remote(&root.join("file")), 10, 4).expect("start"), b"0123");
    assert!(session.resolve(&RemotePath::new(".")).expect("home").as_bytes().starts_with(b"/"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_without_a_size_is_read_to_its_end() {
    let Some(mut session) = session() else { return };
    let version = session.read_start(&RemotePath::new("/proc/version"), 0, 1 << 20).expect("read");
    assert_eq!(version, std::fs::read("/proc/version").expect("version"));
    assert_eq!(session.read_start(&RemotePath::new("/proc/version"), 0, 5).expect("read").len(), 0, "a first part past the limit is not kept");
}

#[test]
fn a_cancelled_upload_leaves_nothing_behind() {
    let Some(mut session) = session() else { return };
    let root = test_folder("sftp-cancel");
    std::fs::create_dir_all(root.join("there")).expect("folder");
    std::fs::write(root.join("big"), noise(8 * 1024 * 1024)).expect("file");
    let request = Request::Upload { from: vec![root.join("big")], to: remote(&root.join("there")) };
    let progress = Arc::new(Progress::default());
    let found = plan(&mut session, &request, &progress.cancel).expect("plan");
    session.cancelled_by(progress.cancel.clone());
    let watched = progress.clone();
    let canceller = std::thread::spawn(move || {
        while watched.bytes.load(Ordering::Relaxed) == 0 {
            std::hint::spin_loop();
        }
        watched.cancel.store(true, Ordering::Release);
    });
    assert_eq!(run(&mut session, &found, &progress), Err(Error::Cancelled));
    canceller.join().expect("canceller");
    assert!(!root.join("there/big").exists());
}

#[test]
fn a_channel_opens_once_and_again_after_its_server_died() {
    let Some(server) = server() else { return };
    let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = opened.clone();
    let ways = move || {
        counted.fetch_add(1, Ordering::Relaxed);
        Ways { own: crate::background::command(&server), shared: None }
    };
    let opener = Opener::new(ways, Arc::default());
    let channel = Arc::new(Channel::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let home = |session: &mut Session| session.resolve(&RemotePath::new("."));
    channel.with(&opener, &cancel, home).expect("first");
    channel.with(&opener, &cancel, home).expect("second");
    assert_eq!(opened.load(Ordering::Relaxed), 1);
    channel.with(&opener, &cancel, |session| { session.killer().expect("killer").kill(); Ok(()) }).expect("kill");
    channel.with(&opener, &cancel, home).expect("after its death");
    assert_eq!(opened.load(Ordering::Relaxed), 2);
    cancel.store(true, Ordering::Release);
    assert_eq!(channel.with(&opener, &cancel, home), Err(Error::Cancelled));
}

#[test]
fn an_ended_channel_opens_nothing_again() {
    let Some(server) = server() else { return };
    let opener = Opener::new(move || Ways { own: crate::background::command(&server), shared: None }, Arc::default());
    let home = |session: &mut Session| session.resolve(&RemotePath::new("."));
    let cancel = Arc::new(AtomicBool::new(false));
    // One at rest.
    let channel = Arc::new(Channel::default());
    channel.with(&opener, &cancel, home).expect("session");
    channel.end(false);
    assert_eq!(channel.with(&opener, &cancel, home), Err(Error::Cancelled));
    // One at work, which finds its server gone.
    let channel = Arc::new(Channel::default());
    let ender = channel.clone();
    let result = channel.with(&opener, &cancel, |session| {
        ender.end(false);
        let started = Instant::now();
        while session.resolve(&RemotePath::new(".")).is_ok() {
            assert!(started.elapsed() < Duration::from_secs(10), "it goes on");
        }
        home(session)
    });
    assert!(result.is_err());
    assert_eq!(channel.with(&opener, &cancel, home), Err(Error::Cancelled));
}

#[test]
fn a_terminal_s_connection_is_used_only_when_no_other_is_let_in() {
    let Some(server) = server() else { return };
    let home = |session: &mut Session| session.resolve(&RemotePath::new("."));
    let run = |own: PathBuf, refused: &Arc<AtomicBool>| {
        let server = server.clone();
        let ways = move || Ways { own: crate::background::command(&own), shared: Some(crate::background::command(&server)) };
        Arc::new(Channel::default()).with(&Opener::new(ways, refused.clone()), &Arc::default(), home).expect("session");
    };
    let refused = Arc::new(AtomicBool::new(false));
    run(server.clone(), &refused);
    assert!(!refused.load(Ordering::Relaxed), "its own way in is open");
    run("no-such-program-here".into(), &refused);
    assert!(refused.load(Ordering::Relaxed), "the next one goes over the terminal at once");
}

/// As with a server that takes the connection and then says nothing.
#[cfg(unix)]
#[test]
fn a_sign_in_that_takes_long_can_be_ended() {
    let ways = || {
        let mut own = crate::background::command("sleep");
        own.arg("30");
        // Being stopped is no reason to try the other way.
        Ways { own, shared: server().map(crate::background::command) }
    };
    let opener = Opener::new(ways, Arc::default());
    let channel = Arc::new(Channel::default());
    let ender = channel.clone();
    let started = Instant::now();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        ender.end(false);
    });
    assert_eq!(channel.with(&opener, &Arc::default(), |session| session.resolve(&RemotePath::new("."))), Err(Error::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_program_that_cannot_start_or_ends_at_once_is_told() {
    let missing = Session::start(crate::background::command("no-such-program-here"), SILENCE, Arc::default()).err().expect("missing");
    assert!(missing.to_string().contains("Cannot run no-such-program-here"));
    let mut command = crate::background::command(crate::git::script_shell());
    command.args(["-c", "echo 'me@host: Permission denied (publickey).' >&2; exit 255"]);
    let refused = Session::start(command, SILENCE, Arc::default()).err().expect("refused");
    assert!(refused.to_string().contains("did not let the file panel in"), "{refused}");
}

/// A server whose answers are written down, whatever it is asked.
fn scripted(answers: Vec<Vec<u8>>) -> Result<Session, Error> {
    let mut bytes = Builder::new(wire::VERSION).number(3).finish();
    bytes.extend(answers.concat());
    Session::over(Cursor::new(bytes), std::io::sink(), None, Duration::from_millis(200), Arc::default())
}

fn names(id: u32, names: &[&[u8]]) -> Vec<u8> {
    let packet = Builder::new(wire::NAME).number(id).number(names.len() as u32);
    names.iter().fold(packet, |packet, name| packet.bytes(name).bytes(b"").number(4).number(0o100_644)).finish()
}

#[test]
fn names_that_lead_elsewhere_are_not_listed() {
    let status = |id, code| Builder::new(wire::STATUS).number(id).number(code).finish();
    let answers = vec![
        Builder::new(wire::HANDLE).number(1).bytes(b"h").finish(),
        names(2, &[b".", b"..", b"../../.bashrc", b"/etc/cron.d/x", b"", b"a\0b", b"good"]),
        status(3, wire::STATUS_EOF),
        status(4, wire::STATUS_OK),
    ];
    let listing = scripted(answers).expect("session").list(&RemotePath::new("/x")).expect("list");
    assert_eq!(listing.entries.iter().map(|entry| entry.name.as_slice()).collect::<Vec<_>>(), [b"good"]);
}

#[test]
fn answers_that_make_no_sense_end_the_session() {
    // Text a shell printed before the server started.
    let hello = Session::over(Cursor::new(b"Welcome to the server!\n".to_vec()), std::io::sink(), None, Duration::from_secs(1), Arc::default());
    assert_eq!(hello.err(), Some(garbled()));
    for answer in [Builder::new(wire::NAME).number(1).number(u32::MAX).finish(), Builder::new(250).number(1).finish(), vec![0, 0, 0, 0, 9], vec![0xff; 40]] {
        let error = scripted(vec![answer]).expect("session").resolve(&RemotePath::new(".")).expect_err("nonsense");
        assert_eq!(error, garbled());
    }
    // More data than was asked for, and none at all.
    for length in [CHUNK as usize + 1, 0] {
        let answers = vec![Builder::new(wire::HANDLE).number(1).bytes(b"h").finish(), Builder::new(wire::DATA).number(2).bytes(&vec![0; length]).finish()];
        assert_eq!(scripted(answers).expect("session").read_start(&RemotePath::new("x"), 0, 1 << 20), Err(garbled()));
    }
}

#[test]
fn an_empty_plan_is_an_error() {
    assert_eq!(Plan::default().count(), 0);
    let folder = test_folder("sftp-nothing");
    let mut session = scripted(Vec::new()).expect("session");
    let request = Request::Upload { from: Vec::new(), to: RemotePath::new("/") };
    assert!(matches!(plan(&mut session, &request, &AtomicBool::new(false)), Err(Error::Local(_))));
    let _ = folder;
}

/// A server that greets and then says nothing.
#[test]
fn a_silent_server_is_not_waited_for_without_end() {
    struct Silent(Cursor<Vec<u8>>);
    impl Read for Silent {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buffer)? {
                0 => loop {
                    std::thread::sleep(Duration::from_secs(60));
                },
                read => Ok(read),
            }
        }
    }
    let hello = Silent(Cursor::new(Builder::new(wire::VERSION).number(3).finish()));
    let mut session = Session::over(hello, std::io::sink(), None, Duration::from_millis(200), Arc::default()).expect("session");
    assert_eq!(session.resolve(&RemotePath::new(".")), Err(Error::Lost("The server does not answer.".to_owned())));
}

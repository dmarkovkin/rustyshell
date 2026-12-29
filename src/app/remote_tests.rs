//! Bookmarks: the server's files, forwarded ports, the user's own hosts, and connecting again.

use std::path::{Path, PathBuf};

use super::*;
use crate::app::add_dialogs::{CONFIG_HOSTS, SAVE};
use crate::app::item_menu::EDIT;
use crate::app::ports_view::{LATER, OPEN, PortsMessage};
use crate::app::remote::{Link, Problem, RemoteMessage, RemotePanel, Stage};
use crate::app::remote_view::{self, CONNECT, DISCONNECT, DISCONNECT_COPYING, DOWNLOAD, PATH, REPLACE, SKIP, TURN_ON, UP};
use crate::app::top_bar::{FILES, PORTS, RECONNECT, REMOTE_FILES};
use crate::ports::Direction;
use crate::preview::load::Content;
use crate::sftp::RemotePath;
use crate::ssh_agent::Offer;
use crate::ssh_config::ConfigHost;

fn send(message: RemoteMessage) -> Message {
    Message::Remote(message)
}

fn remote(app: &App) -> &RemotePanel {
    app.workspaces[0].remote.as_ref().expect("panel")
}

fn on_server(path: &Path) -> RemotePath {
    let path = path.display().to_string();
    RemotePath::new(if cfg!(windows) { format!("/{}", path.replace('\\', "/")) } else { path })
}

fn rows(app: &App) -> Vec<String> {
    remote(app).tree.list().iter().map(|row| row.line.pieces.iter().map(|piece| piece.text.as_str()).collect()).collect()
}

/// A bookmark whose panel talks to the file server of this computer and shows `folder`. Without
/// such a server there is nothing to test.
fn showing(folder: &Path) -> Option<App> {
    let server = crate::sftp::tests::server()?;
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    let mut panel = RemotePanel::default();
    panel.server = Some(server);
    app.workspaces[0].remote = Some(panel);
    run(&mut app, Message::ToggleFiles);
    assert!(remote(&app).tree.root().is_some(), "{:?}", remote(&app).problem);
    run(&mut app, send(RemoteMessage::EditPath));
    assert!(!app.keyboard_is_free(), "the path is typed");
    run(&mut app, send(RemoteMessage::PathChanged(on_server(folder).to_string())));
    run(&mut app, send(RemoteMessage::SubmitPath));
    assert_eq!(remote(&app).problem, None);
    assert!(app.keyboard_is_free());
    Some(app)
}

fn server_folder(label: &str) -> PathBuf {
    let root = crate::test_folder::test_folder(label);
    std::fs::create_dir_all(root.join("www")).expect("folder");
    std::fs::write(root.join("www/index.html"), "<p>hello</p>").expect("file");
    std::fs::write(root.join("notes.txt"), "one\ntwo\n").expect("file");
    root
}

#[test]
fn the_server_s_folders_open_and_its_files_show() {
    let root = server_folder("remote-browse");
    let Some(mut app) = showing(&root) else { return };
    assert_eq!(rows(&app), ["www", "notes.txt"]);
    run(&mut app, send(RemoteMessage::Click(0)));
    assert_eq!(rows(&app), ["www", "index.html", "notes.txt"]);
    run(&mut app, send(RemoteMessage::Click(2)));
    let Some(Content::Text(lines)) = &remote(&app).viewer.content else { panic!("{:?}", remote(&app).viewer.content) };
    assert_eq!(lines.len(), 2);
    ui(&app).find("notes.txt  8 B").expect("the chosen file and its size");
    // The search works as in the panel of a local folder.
    run(&mut app, Message::ToggleSearch);
    run(&mut app, Message::SearchChanged("two".to_owned()));
    assert_eq!(remote(&app).viewer.search.as_ref().map(|search| search.matches.len()), Some(1));
    run(&mut app, Message::Escape);
    apply_and_run(&mut app, |ui| {
        ui.click(tool_id(UP)).expect("the folder above");
    });
    assert_eq!(remote(&app).tree.root(), on_server(&root).parent().as_ref());
}

#[test]
fn a_folder_that_is_not_there_leaves_the_shown_one() {
    let root = server_folder("remote-missing");
    let Some(mut app) = showing(&root) else { return };
    run(&mut app, send(RemoteMessage::EditPath));
    run(&mut app, send(RemoteMessage::PathChanged("missing".to_owned())));
    run(&mut app, send(RemoteMessage::SubmitPath));
    assert!(remote(&app).problem.as_ref().is_some_and(|problem| problem.ends_with("it is not there")), "{:?}", remote(&app).problem);
    assert_eq!(rows(&app), ["www", "notes.txt"]);
    assert_eq!(remote(&app).path.as_deref(), Some("missing"), "it can be corrected");
    ui(&app).find(iced::widget::Id::new("remote-path")).expect("the field");
}

#[test]
fn a_file_is_downloaded_and_a_second_time_after_a_question() {
    let root = server_folder("remote-down");
    let here = crate::test_folder::test_folder("remote-down-here");
    let Some(mut app) = showing(&root) else { return };
    assert!(ui(&app).find(tool_id(DOWNLOAD)).is_err(), "nothing is chosen");
    run(&mut app, send(RemoteMessage::Click(1)));
    ui(&app).find(tool_id(DOWNLOAD)).expect("the button");
    let from = on_server(&root).join(b"notes.txt");
    let download = || send(RemoteMessage::DownloadTo { workspace: 1, from: from.clone(), picked: Ok(Some(here.clone())) });
    run(&mut app, download());
    assert_eq!(std::fs::read(here.join("notes.txt")).expect("file"), b"one\ntwo\n");
    ui(&app).find("Downloaded notes.txt").expect("the outcome");
    std::fs::write(here.join("notes.txt"), "mine").expect("file");
    run(&mut app, download());
    assert!(matches!(remote(&app).transfers.front().map(|transfer| &transfer.stage), Some(Stage::Asking(_))));
    assert_eq!(std::fs::read(here.join("notes.txt")).expect("file"), b"mine");
    ui(&app).find("notes.txt is there already.").expect("the question");
    assert!(ui(&app).find(SKIP).is_err(), "there is nothing besides it to copy");
    // Another one waits for the answer.
    run(&mut app, send(RemoteMessage::DownloadTo { workspace: 1, from: on_server(&root).join(b"www"), picked: Ok(Some(here.clone())) }));
    assert_eq!(remote(&app).transfers.len(), 2);
    assert!(!app.copying(), "nothing goes on until the answer");
    apply_and_run(&mut app, |ui| {
        ui.click(REPLACE).expect("the answer");
    });
    assert_eq!(std::fs::read(here.join("notes.txt")).expect("file"), b"one\ntwo\n");
    assert!(here.join("www/index.html").is_file());
    assert!(remote(&app).transfers.is_empty());
    run(&mut app, send(RemoteMessage::Dismiss));
    assert!(remote(&app).outcome.is_none());
}

#[test]
fn an_upload_can_skip_what_is_there() {
    let root = server_folder("remote-skip");
    let here = crate::test_folder::test_folder("remote-skip-here");
    for name in ["index.html", "new.css"] {
        std::fs::write(here.join(name), "mine").expect("file");
    }
    let Some(mut app) = showing(&root) else { return };
    run(&mut app, send(RemoteMessage::Click(0)));
    let to = remote(&app).tree.target().expect("target");
    assert_eq!(to, on_server(&root).join(b"www"), "the chosen folder");
    run(&mut app, send(RemoteMessage::UploadPicked { workspace: 1, to, picked: Ok(vec![here.join("index.html"), here.join("new.css")]) }));
    ui(&app).find("index.html is there already.").expect("the question");
    apply_and_run(&mut app, |ui| {
        ui.click(SKIP).expect("the answer");
    });
    assert_eq!(std::fs::read(root.join("www/index.html")).expect("file"), b"<p>hello</p>");
    assert_eq!(std::fs::read(root.join("www/new.css")).expect("file"), b"mine");
    assert_eq!(rows(&app), ["www", "index.html", "new.css", "notes.txt"], "the new file shows at once");
}

#[test]
fn a_question_can_be_cancelled_and_a_failure_is_told() {
    let root = server_folder("remote-cancel");
    let Some(mut app) = showing(&root) else { return };
    let from = on_server(&root).join(b"notes.txt");
    run(&mut app, send(RemoteMessage::DownloadTo { workspace: 1, from, picked: Ok(Some(root.clone())) }));
    assert_eq!(remote(&app).transfers.len(), 1);
    run(&mut app, send(RemoteMessage::Cancel));
    assert!(remote(&app).transfers.is_empty());
    let from = on_server(&root).join(b"gone");
    run(&mut app, send(RemoteMessage::DownloadTo { workspace: 1, from, picked: Ok(Some(root.clone())) }));
    let outcome = remote(&app).outcome.as_ref().expect("outcome");
    assert!(outcome.failed);
    assert_eq!(outcome.words, "gone: it is not there");
}

#[test]
fn closing_the_window_while_files_are_copied_asks_first() {
    use crate::app::window_frame::WindowMessage;
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    app.workspaces[0].tabs = None;
    app.workspaces[0].remote = Some(RemotePanel::default());
    // Its background work is not run, so it stays under way.
    let _ = app.update(send(RemoteMessage::DownloadTo { workspace: 1, from: RemotePath::new("/x"), picked: Ok(Some(std::env::temp_dir())) }));
    assert!(app.copying());
    let _ = app.update(Message::Window(WindowMessage::CloseRequested));
    assert!(app.window.confirming_close);
    ui(&app).find("Files are being copied. Closing leaves them incomplete.").expect("the reason");
}

#[test]
fn a_bookmark_s_panel_opens_only_when_asked() {
    let mut app = app("cat");
    let _ = app.update(Message::ToggleFiles);
    ui(&app).find(tool_id(FILES)).expect("the local panel's button");
    as_bookmark(&mut app, None);
    assert!(!app.shows_panel(&app.workspaces[0]), "the local panel does not sign in to a server");
    ui(&app).find(tool_id(REMOTE_FILES)).expect("the button");
    let _ = app.update(Message::ToggleFiles);
    assert!(app.shows_panel(&app.workspaces[0]) && app.files_open);
    ui(&app).find("Connecting…").expect("the panel");
    assert!(ui(&app).find(tool_id(PATH)).is_err(), "no folder is known yet");
    let request = send(RemoteMessage::Opened { workspace: 1, request: 1, result: Err(Problem { words: "ssh: no route".to_owned(), offer: None }) });
    let _ = app.update(request);
    ui(&app).find("ssh: no route").expect("the reason");
    ui(&app).find("Try again").expect("the button");
    let _ = app.update(Message::ToggleFiles);
    assert!(!app.shows_panel(&app.workspaces[0]));
}

#[test]
fn the_panel_disconnects_and_connects_to_the_same_folder() {
    let root = server_folder("remote-disconnect");
    let Some(mut app) = showing(&root) else { return };
    run(&mut app, send(RemoteMessage::Click(0)));
    run(&mut app, send(RemoteMessage::Click(2)));
    run(&mut app, Message::ToggleSearch);
    assert!(!app.keyboard_is_free());
    apply_and_run(&mut app, |ui| {
        ui.click(tool_id(DISCONNECT)).expect("the button");
    });
    assert_eq!(remote(&app).link, Link::Down);
    assert!(app.keyboard_is_free(), "the search went with the file");
    ui(&app).find("Disconnected.").expect("how it stands");
    assert!(ui(&app).find(tool_id(DISCONNECT)).is_err() && ui(&app).find(tool_id(remote_view::RECONNECT)).is_err());
    // Neither closing and opening the panel nor files chosen before connect by themselves.
    run(&mut app, Message::ToggleFiles);
    run(&mut app, Message::ToggleFiles);
    run(&mut app, send(RemoteMessage::Refresh));
    run(&mut app, send(RemoteMessage::DownloadTo { workspace: 1, from: on_server(&root).join(b"notes.txt"), picked: Ok(Some(root.join("www"))) }));
    assert_eq!(remote(&app).link, Link::Down);
    assert!(!root.join("www/notes.txt").exists());
    ui(&app).find("Not connected: notes.txt").expect("why nothing was copied");

    std::fs::write(root.join("www/new.css"), "").expect("file");
    apply_and_run(&mut app, |ui| {
        ui.click(CONNECT).expect("the button");
    });
    assert_eq!(remote(&app).link, Link::Up);
    assert_eq!(rows(&app), ["www", "index.html", "new.css", "notes.txt"], "the same folders, read anew");
    assert!(matches!(&remote(&app).viewer.content, Some(Content::Text(lines)) if lines.len() == 2), "the file shows again");
    std::fs::remove_file(root.join("www/new.css")).expect("file");
    apply_and_run(&mut app, |ui| {
        ui.click(tool_id(remote_view::RECONNECT)).expect("the button");
    });
    assert_eq!((remote(&app).link, rows(&app).len()), (Link::Up, 3));
}

#[test]
fn a_folder_that_is_gone_makes_way_for_the_home_folder() {
    let root = server_folder("remote-gone");
    let Some(mut app) = showing(&root) else { return };
    run(&mut app, send(RemoteMessage::Disconnect));
    std::fs::remove_dir_all(&root).expect("remove");
    run(&mut app, send(RemoteMessage::Reconnect));
    assert_eq!(remote(&app).link, Link::Up);
    assert!(remote(&app).tree.root().is_some_and(|shown| *shown != on_server(&root)));
}

#[test]
fn disconnecting_ends_the_copying_and_ignores_late_answers() {
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    let _ = app.update(Message::ToggleFiles);
    ui(&app).find(tool_id(DISCONNECT)).expect("also a sign-in can be ended");
    // Its background work is not run, so both stay under way.
    for name in ["/one", "/two"] {
        let _ = app.update(send(RemoteMessage::DownloadTo { workspace: 1, from: RemotePath::new(name), picked: Ok(Some(std::env::temp_dir())) }));
    }
    apply(&mut app, |ui| {
        ui.click(tool_id(DISCONNECT_COPYING)).expect("the button says what it ends");
    });
    assert!(!app.copying() && remote(&app).transfers.is_empty());
    ui(&app).find("Cancelled: one (and 1 more)").expect("what was ended");
    let late = Err(Problem { words: "late".to_owned(), offer: None });
    let _ = app.update(send(RemoteMessage::Opened { workspace: 1, request: 1, result: late }));
    assert_eq!((remote(&app).link, &remote(&app).problem), (Link::Down, &None));
}

/// A bookmark whose panel was not let in for want of the key at `key`.
fn locked_out(key: &Path, running: bool) -> App {
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    let _ = app.update(Message::ToggleFiles);
    let offer = Some(Offer { running, keys: vec![key.to_path_buf()] });
    let _ = app.update(send(RemoteMessage::Opened { workspace: 1, request: 1, result: Err(Problem { words: "not let in".to_owned(), offer }) }));
    app
}

#[test]
fn a_key_with_a_passphrase_leads_to_the_agent() {
    let mut app = locked_out(Path::new("/keys/work"), false);
    ui(&app).find("not let in").expect("the reason");
    assert!(ui(&app).find("Add keys/work").is_err(), "nobody takes it yet");
    let messages = collect(&app, |ui| {
        ui.click(TURN_ON).expect("the button");
    });
    assert!(messages.iter().any(|message| matches!(message, Message::Remote(RemoteMessage::TurnOnAgent))), "{messages:?}");
    // The message itself would turn the service on, on the computer that runs the tests.
    app.workspaces[0].remote.as_mut().expect("panel").turning_on = true;
    assert!(ui(&app).find(TURN_ON).is_err(), "once is enough");
    ui(&app).find("Waiting for Windows…").expect("what goes on");
    let _ = app.update(send(RemoteMessage::AgentTurnedOn { workspace: 1, result: Ok(false) }));
    ui(&app).find(TURN_ON).expect("the user said no, and can think again");
    let _ = app.update(send(RemoteMessage::AgentTurnedOn { workspace: 1, result: Err("no agent".to_owned()) }));
    ui(&app).find("no agent").expect("the reason");
    ui(&app).find(TURN_ON).expect("another try");
    let _ = app.update(send(RemoteMessage::AgentTurnedOn { workspace: 1, result: Ok(true) }));
    ui(&app).find("Connecting…").expect("the panel tries again by itself");
}

#[test]
fn a_key_is_added_in_a_terminal_and_the_panel_tries_again() {
    let mut app = locked_out(Path::new("/keys/work"), true);
    let add = |app: &mut App| apply(app, |ui| {
        ui.click("Add keys/work").expect("the button");
    });
    add(&mut app);
    let tabs = app.active_tabs().expect("tabs");
    let id = tabs.active().id;
    assert!(tabs.active().adds_key && tabs.active().ports.is_empty() && tabs.active().socket.is_none());
    assert_eq!((tabs.iter().count(), tabs.active().label()), (2, "Add keys/work"));
    add(&mut app);
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 2, "it asks already");

    // A failure stays to be read. There is no connection to make again.
    app.handle_terminal_event(ssh_exited(id, 1));
    ui(&app).find("ssh-add failed (exit code 1)").expect("the failure");
    assert!(ui(&app).find(RECONNECT).is_err());
    let _ = app.update(Message::Reconnect(id));
    assert_eq!(app.active_tabs().expect("tabs").active().id, id);

    add(&mut app);
    let id = app.active_tabs().expect("tabs").active().id;
    app.handle_terminal_event(ssh_exited(id, 0));
    assert!(app.locate(id).is_none(), "it has done its work");
    assert!(remote(&app).offer.is_none() && remote(&app).problem.is_none());
    ui(&app).find("Connecting…").expect("the panel tries again by itself");
}

fn ports(message: PortsMessage) -> Message {
    Message::Ports(message)
}

fn add_port(app: &mut App, direction: Direction, text: &str) {
    let _ = app.update(ports(PortsMessage::Direction(direction)));
    let _ = app.update(ports(PortsMessage::Changed(text.to_owned())));
    let _ = app.update(ports(PortsMessage::Add));
}

#[test]
fn ports_are_kept_and_open_with_the_next_connection() {
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    apply(&mut app, |ui| {
        ui.click(tool_id(PORTS)).expect("the button");
    });
    add_port(&mut app, Direction::Local, "8080:80");
    add_port(&mut app, Direction::Dynamic, "1080");
    ui(&app).find(LATER).expect("nobody carries it yet");
    assert!(ui(&app).find(tool_id(OPEN)).is_err());
    add_port(&mut app, Direction::Local, "8080:other:81");
    assert!(app.ports_dialog.as_ref().expect("dialog").error.is_some(), "one port listens once");
    add_port(&mut app, Direction::Local, "nonsense");
    assert!(app.ports_dialog.as_ref().expect("dialog").error.is_some());
    let saved = |app: &App| app.store.load().workspaces[0].ssh.clone().expect("bookmark").forwards;
    assert_eq!(saved(&app).iter().map(crate::ports::Forward::value).collect::<Vec<_>>(), ["8080:localhost:80", "1080"]);

    // A terminal carries them, and a second one leaves them to it.
    let all = app.workspaces[0].missing_ports();
    assert_eq!(all.len(), 2);
    app.active_tabs_mut().expect("tabs").active_mut().ports = all;
    assert!(app.workspaces[0].missing_ports().is_empty());
    ui(&app).find(tool_id(OPEN)).expect("the page of the first port");
    let messages = collect(&app, |ui| {
        ui.click(tool_id(OPEN)).expect("the link");
    });
    assert!(messages.iter().any(|message| matches!(message, Message::Ports(PortsMessage::Browse(address)) if address == "http://localhost:8080")), "{messages:?}");
    let _ = app.update(Message::Escape);
    let _ = app.update(Message::Groups(crate::app::groups::GroupMessage::Menu(crate::app::groups::ItemMenu::Workspace(1))));
    ui(&app).find("Open localhost:8080").expect("the menu leads there too");
    // One that failed carries nothing any more.
    app.active_tabs_mut().expect("tabs").active_mut().failed = Some(255);
    assert_eq!(app.workspaces[0].missing_ports().len(), 2);

    let _ = app.update(ports(PortsMessage::Open(1)));
    let _ = app.update(ports(PortsMessage::Remove(0)));
    let _ = app.update(ports(PortsMessage::Remove(7)));
    assert_eq!(saved(&app).len(), 1);
}

#[test]
fn a_port_that_did_not_open_is_not_shown_as_open() {
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    let forward = crate::ports::Forward::parse(Direction::Local, "8080").expect("port");
    app.workspaces[0].record.ssh.as_mut().expect("bookmark").forwards.push(forward.clone());
    let tab = app.active_tabs_mut().expect("tabs").active_mut();
    tab.ports.push(forward.clone());
    let terminal = tab.id;
    let _ = app.update(ports(PortsMessage::Opened { terminal, forward: forward.clone(), result: Err("in use".to_owned()) }));
    assert!(!app.workspaces[0].carries(&forward));
    assert!(app.notice.as_ref().is_some_and(|notice| notice.contains("localhost:8080") && notice.contains("in use")));
}

#[test]
fn a_failed_connection_is_made_again_in_its_place() {
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    app.workspaces[0].record.ssh = Some(crate::ssh::SshBookmark::parse("me@127.0.0.1:1").expect("bookmark"));
    app.active_tabs_mut().expect("tabs").active_mut().name = Some("logs".to_owned());
    let id = app.active_tabs().expect("tabs").active().id;
    assert!(ui(&app).find(RECONNECT).is_err());
    let _ = app.update(Message::Reconnect(id));
    assert_eq!(app.active_tabs().expect("tabs").active().id, id, "one that runs is left alone");
    app.active_tabs_mut().expect("tabs").active_mut().busy = true;
    app.handle_terminal_event(ssh_exited(id, 255));
    app.handle_terminal_event(TerminalEvent::Activity { id, busy: true });
    assert!(!app.active_tabs().expect("tabs").active().busy, "nothing works there any more");
    apply(&mut app, |ui| {
        ui.click(RECONNECT).expect("the button");
    });
    let tabs = app.active_tabs().expect("tabs");
    assert_eq!(tabs.iter().count(), 1);
    assert!(tabs.active().id != id && tabs.active().failed.is_none());
    assert_eq!(tabs.active().name.as_deref(), Some("logs"));
}

#[test]
fn a_full_form_keeps_its_buttons_in_the_window() {
    let mut app = app("cat");
    let _ = app.update(Message::StartAddSsh);
    let form = app.ssh_form.as_mut().expect("form");
    form.hosts = (0..30).map(|number| ConfigHost { alias: format!("host{number}"), ..ConfigHost::default() }).collect();
    form.keys = (0..60).map(|number| PathBuf::from(format!("/keys/a-rather-long-name-{number}"))).collect();
    app.ssh_key_folders = (0..20).map(|number| PathBuf::from(format!("/keys/{number}"))).collect();
    let mut view: Simulator<'_, Message, Theme, Renderer> = Simulator::with_size(iced::Settings::default(), iced::Size::new(1000.0, 620.0), app.view());
    let button = view.find("Connect").expect("the button").bounds();
    assert!(button.y + button.height <= 620.0, "{button:?}");
}

#[test]
fn hosts_of_the_user_s_settings_fill_the_form() {
    let mut app = app("cat");
    let _ = app.update(Message::StartAddSsh);
    let host = ConfigHost { alias: "web".to_owned(), host_name: Some("10.0.0.5".to_owned()), user: Some("deploy".to_owned()), port: None };
    app.ssh_form.as_mut().expect("form").hosts = vec![host];
    ui(&app).find(CONFIG_HOSTS).expect("the list");
    ui(&app).find("deploy@10.0.0.5").expect("where it leads");
    apply(&mut app, |ui| {
        ui.click("web").expect("the host");
    });
    assert_eq!(app.ssh_form.as_ref().expect("form").target, "web");
}

/// The form that changes the bookmark, opened from its menu.
fn editing(app: &mut App) {
    let _ = app.update(Message::Groups(crate::app::groups::GroupMessage::Menu(crate::app::groups::ItemMenu::Workspace(1))));
    apply(app, |ui| {
        ui.click(EDIT).expect("the menu's line");
    });
}

fn bookmark(app: &App) -> crate::ssh::SshBookmark {
    app.store.load().workspaces[0].ssh.clone().expect("bookmark")
}

#[test]
fn a_bookmark_s_address_user_and_key_can_be_changed() {
    let mut app = app("cat");
    let old = PathBuf::from("/keys/old");
    as_bookmark(&mut app, Some(old.clone()));
    let forward = crate::ports::Forward::parse(Direction::Local, "8080").expect("port");
    let record = &mut app.workspaces[0].record;
    record.ssh = Some(crate::ssh::SshBookmark { key: Some(old.clone()), forwards: vec![forward.clone()], ..crate::ssh::SshBookmark::parse("me@host:2222").expect("bookmark") });
    record.name = "me@host:2222".to_owned();
    editing(&mut app);
    let form = app.ssh_form.as_ref().expect("form");
    assert_eq!((form.target.as_str(), form.user.as_str()), ("host:2222", "me"));
    assert!(form.keys.contains(&old), "its key shows, wherever it lies");
    assert!(!app.keyboard_is_free());
    ui(&app).find("Edit SSH connection").expect("the window");
    ui(&app).find("Open terminals stay connected as they are.").expect("what it does not do");
    let _ = app.update(Message::SshUserChanged("root".to_owned()));
    let _ = app.update(Message::SshTargetChanged("other".to_owned()));
    let _ = app.update(Message::SshKey(None));
    apply(&mut app, |ui| {
        ui.click(SAVE).expect("the button");
    });
    assert!(app.ssh_form.is_none());
    let changed = bookmark(&app);
    assert_eq!((changed.label().as_str(), changed.key), ("root@other", None));
    assert_eq!(changed.forwards, [forward], "what the form does not show stays");
    assert_eq!(app.workspaces[0].record.name, "root@other", "a name nobody chose follows");
    assert_eq!((app.workspaces.len(), app.active_tabs().expect("tabs").iter().count()), (1, 1));

    // Without a user `ssh` decides, and a name the user gave stays.
    app.workspaces[0].record.name = "Server".to_owned();
    editing(&mut app);
    let _ = app.update(Message::SshUserChanged(" ".to_owned()));
    let _ = app.update(Message::SubmitSsh);
    assert_eq!((bookmark(&app).label().as_str(), app.workspaces[0].record.name.as_str()), ("other", "Server"));
}

#[test]
fn a_wrong_address_is_not_saved_and_a_whole_one_can_be_pasted() {
    let mut app = app("cat");
    as_bookmark(&mut app, None);
    let before = app.workspaces[0].record.ssh.clone();
    editing(&mut app);
    for (user, target) in [("me", ""), ("me", "-oProxyCommand=x"), ("a b", "host"), ("me", "host:port")] {
        let _ = app.update(Message::SshUserChanged(user.to_owned()));
        let _ = app.update(Message::SshTargetChanged(target.to_owned()));
        let _ = app.update(Message::SubmitSsh);
        assert!(app.ssh_form.as_ref().is_some_and(|form| form.error.is_some()), "{user} {target}");
        assert_eq!(app.workspaces[0].record.ssh, before);
    }
    let _ = app.update(Message::SshTargetChanged("deploy@web:2200".to_owned()));
    let form = app.ssh_form.as_ref().expect("form");
    assert_eq!((form.user.as_str(), form.target.as_str()), ("deploy", "web:2200"));
    let _ = app.update(Message::Escape);
    assert_eq!(app.workspaces[0].record.ssh, before);
}

#[test]
fn the_file_panel_leaves_the_old_server() {
    let root = server_folder("remote-edited");
    let Some(mut app) = showing(&root) else { return };
    app.active_tabs_mut().expect("tabs").active_mut().socket = Some(root.join("socket"));
    let _ = app.update(Message::EditSsh(1));
    let _ = app.update(Message::SubmitSsh);
    assert!(remote(&app).tree.root().is_some(), "nothing changed");
    let _ = app.update(Message::EditSsh(1));
    let _ = app.update(Message::SshTargetChanged("elsewhere".to_owned()));
    let _ = app.update(Message::SubmitSsh);
    assert!(remote(&app).open && remote(&app).tree.root().is_none());
    assert_eq!(app.active_tabs().expect("tabs").active().socket, None, "its terminal leads to the old one");
    ui(&app).find("Connecting…").expect("the new server is asked at once");
}

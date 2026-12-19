//! The graph, the activity list and the status bar.

use super::*;
use crate::graph::{Graph, Scope};

fn repository_app() -> App {
    let mut app = super::workspaces::with_repository(Isolation::Full);
    let _ = app.update(Message::ToggleFiles);
    // Status arrives through a task, which tests do not run.
    app.workspaces[0].git = crate::git::parse_status("# branch.head trunk\n");
    let _ = app.update(Message::SetPanelMode(super::super::file_panel::PanelMode::Git));
    let scope = Scope::default();
    let output = crate::git::run(app.git_command(0, crate::git::graph_arguments(scope)).expect("command")).expect("log");
    let graph = Graph::new(crate::graph::parse(&output, scope));
    let _ = app.update(Message::HistoryLoaded { workspace: 1, history: Ok(std::sync::Arc::new(graph)) });
    app
}

#[test]
fn the_graph_shows_the_branch_and_the_commit() {
    let app = repository_app();
    let mut view = ui(&app);
    assert!(view.find("first commit").is_ok());
    // The branch appears on its commit and in the panel's header.
    assert!(view.find("trunk").is_ok());
    assert!(view.find("All branches").is_ok());
}

#[test]
fn choosing_the_current_branch_changes_the_scope() {
    let mut app = repository_app();
    apply(&mut app, |ui| {
        ui.click("Current").expect("scope button");
    });
    let panel = app.workspaces[0].files.as_ref().expect("panel");
    assert_eq!(panel.scope, Scope { all: false, remotes: true });
}

#[test]
fn the_activity_list_shows_every_terminal_and_switches_to_it() {
    let mut app = super::workspaces::with_workspaces(&["one", "two"]);
    let _ = app.update(Message::SelectWorkspace(2));
    let other = app.active_tabs().expect("tabs").active().id;
    let _ = app.update(Message::SelectWorkspace(1));
    let mut view = ui(&app);
    assert!(view.find("Idle 2").is_ok(), "both terminals wait");
    drop(view);
    let _ = app.update(Message::FocusTab(other));
    assert_eq!(app.active, Some(1));
    assert_eq!(app.active_tabs().expect("tabs").active().id, other);
}

#[test]
fn the_shell_and_the_level_are_named() {
    let app = app("cat");
    let mut view = ui(&app);
    assert!(view.find("sh").is_ok(), "the shell's name");
    assert!(view.find("full").is_ok(), "the level, in the status bar");
    assert!(view.find("0 busy").is_err(), "the marks tell how terminals do, not the status bar");
}


#[test]
fn a_bookmark_signs_in_with_the_chosen_key() {
    let mut app = app("cat");
    let _ = app.update(Message::StartAddSsh);
    let chosen = crate::app::forms::ssh_folder().expect("home").join("id_ed25519_work");
    if let Some(form) = &mut app.ssh_form {
        form.keys = vec![chosen.clone()];
    }
    assert!(ui(&app).find("id_ed25519_work").is_ok(), "the form offers the keys in ~/.ssh by name");
    let _ = app.update(Message::SshKey(Some(chosen.clone())));
    let _ = app.update(Message::SshTargetChanged("me@127.0.0.1:2222".to_owned()));
    let _ = app.update(Message::SubmitSsh);
    let bookmark = app.workspaces.iter().find_map(|item| item.record.ssh.clone()).expect("bookmark");
    let key = bookmark.key.clone().expect("key");
    assert_eq!(key, chosen);
    let (_, arguments) = bookmark.command();
    assert!(arguments.windows(2).any(|pair| pair[0] == "-i" && pair[1] == key.display().to_string()));
}

#[test]
fn a_key_folder_of_the_user_s_offers_its_keys_and_is_remembered() {
    let folder = std::env::temp_dir().join(format!("rusty-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("folder");
    let key = folder.join("deploy");
    std::fs::write(&key, "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n").expect("key");
    let empty = folder.join("empty");
    std::fs::create_dir_all(&empty).expect("empty");
    let mut app = app("cat");
    let _ = app.update(Message::StartAddSsh);
    let _ = app.update(Message::SshFolderChanged(empty.display().to_string()));
    let _ = app.update(Message::AddSshFolder);
    assert!(app.ssh_form.as_ref().expect("form").folder_error.is_some(), "a folder without keys is refused");
    let _ = app.update(Message::SshFolderPicked(Ok(Some(folder.clone()))));
    let resolved = crate::store::resolve_directory(&folder.display().to_string()).expect("resolved");
    assert_eq!(app.ssh_key_folders.as_slice(), std::slice::from_ref(&resolved));
    let offered = app.ssh_form.as_ref().expect("form").keys.clone();
    assert!(offered.contains(&resolved.join("deploy")), "{offered:?}");
    let _ = ui(&app);
    // The next form offers it again.
    let _ = app.update(Message::Escape);
    let _ = app.update(Message::StartAddSsh);
    assert!(app.ssh_form.as_ref().expect("form").keys.contains(&resolved.join("deploy")));
    let _ = app.update(Message::SshKey(Some(resolved.join("deploy"))));
    let _ = app.update(Message::RemoveSshFolder(resolved.clone()));
    let form = app.ssh_form.as_ref().expect("form");
    assert!(app.ssh_key_folders.is_empty());
    assert!(!form.keys.contains(&resolved.join("deploy")));
    assert_eq!(form.key, None, "a key of a removed folder is no longer chosen");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn ctrl_click_on_a_printed_path_asks_to_open_it() {
    use crate::terminal::paths::PrintedPath;
    let mut app = app("printf 'error at src/main.rs:12:4\\n'; cat");
    wait_for(&app, "main.rs");
    settle(&mut app);
    let row = row_of(&app, "main.rs");
    let messages = collect(&app, |ui| {
        ui.point_at(cell_center(12, row));
        ui.simulate([Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::CTRL)), press(Button::Left)]);
    });
    let expected = PrintedPath { path: "src/main.rs".to_owned(), line: Some(12) };
    assert!(messages.iter().any(|message| matches!(message, Message::View(Action::OpenPath(path)) if *path == expected)), "{messages:?}");
}

#[test]
fn keep_awake_is_offered_on_windows_only() {
    use crate::app::icons::tool_id;
    use crate::app::status_bar::KEEP_AWAKE;
    let mut app = app("cat");
    let shown = ui(&app).find(tool_id(KEEP_AWAKE)).is_ok();
    assert_eq!(shown, cfg!(windows));
    let _ = app.update(Message::ToggleKeepAwake);
    assert_eq!(app.keep_awake.is_some(), cfg!(windows));
    let _ = app.update(Message::ToggleKeepAwake);
    assert!(app.keep_awake.is_none(), "a second press ends it");
}

#[test]
fn dragging_a_divider_changes_and_keeps_the_width() {
    use crate::app::resize::{DEFAULT_FILES, DEFAULT_SIDEBAR, Divider, ResizeMessage};
    let mut app = app("cat");
    let drag = |app: &mut App, divider, from: f32, to: f32| {
        for message in [ResizeMessage::Start(divider), ResizeMessage::Move(from), ResizeMessage::Move(to), ResizeMessage::End] {
            let _ = app.update(Message::Resize(message));
        }
    };
    drag(&mut app, Divider::Sidebar, 250.0, 330.0);
    drag(&mut app, Divider::Files, 900.0, 800.0);
    assert_eq!(app.sidebar_width, DEFAULT_SIDEBAR + 80.0);
    assert_eq!(app.files_width, DEFAULT_FILES + 100.0, "dragging left widens the panel");
    let saved = app.store.load();
    assert_eq!((saved.sidebar_width, saved.files_width), (Some(DEFAULT_SIDEBAR + 80.0), Some(DEFAULT_FILES + 100.0)));

    drag(&mut app, Divider::Sidebar, 0.0, 5000.0);
    assert!(app.sidebar_width <= 600.0, "widths stay sensible");
    let _ = app.update(Message::Resize(ResizeMessage::Reset(Divider::Sidebar)));
    assert_eq!(app.sidebar_width, DEFAULT_SIDEBAR);
    assert!(!app.dragging());
}

#[test]
fn the_gap_after_the_sidebar_is_the_handle() {
    use crate::app::resize::{Divider, ResizeMessage};
    use crate::app::view::GAP;
    let app = app("cat");
    let gap = Point::new(GAP + app.sidebar_width + GAP / 2.0, 300.0);
    let messages = collect(&app, |ui| {
        ui.point_at(gap);
        ui.simulate([moved(gap), press(Button::Left)]);
    });
    assert!(messages.iter().any(|message| matches!(message, Message::Resize(ResizeMessage::Start(Divider::Sidebar)))), "{messages:?}");
}

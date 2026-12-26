//! The graph, the list of terminals and the top bar.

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
fn the_sidebar_lists_every_terminal_and_switches_to_it() {
    let mut app = super::workspaces::with_workspaces(&["one", "two"]);
    let _ = app.update(Message::SelectWorkspace(2));
    let tab = app.active_tabs_mut().expect("tabs").active_mut();
    tab.title = "far-away".to_owned();
    let other = tab.id;
    let _ = app.update(Message::SelectWorkspace(1));
    apply(&mut app, |ui| {
        ui.click("far-away").expect("the other workspace's terminal");
    });
    assert_eq!(app.active, Some(1));
    assert_eq!(app.active_tabs().expect("tabs").active().id, other);
}

#[test]
fn the_menu_of_a_line_leads_to_the_levels_and_starts_nothing() {
    let mut app = super::workspaces::with_workspaces(&["one", "two"]);
    (app.workspaces[0].tabs, app.active) = (None, None);
    apply(&mut app, |ui| {
        let line = ui.find("one").expect("the first workspace").bounds().center();
        ui.point_at(line);
        ui.simulate([press(Button::Right), release(Button::Right)]);
    });
    apply(&mut app, |ui| {
        ui.click(super::super::item_menu::LEVEL).expect("the item of the menu");
    });
    assert_eq!(app.level_menu.map(|menu| menu.workspace), Some(1));
    assert!(app.workspaces[0].tabs.is_none() && app.active.is_none(), "the line was not pressed");
}

#[test]
fn the_level_is_named() {
    let app = app("cat");
    let mut view = ui(&app);
    assert!(view.find("Full").is_ok(), "the level, in the top bar");
}

#[test]
fn the_top_bar_opens_a_terminal_with_the_default_shell_or_another() {
    use super::super::top_bar::{OPEN_TERMINAL, SHELLS};
    let mut app = app("cat");
    let count = |app: &App| app.active_tabs().expect("tabs").iter().count();
    apply(&mut app, |ui| {
        ui.click(tool_id(OPEN_TERMINAL)).expect("plus button");
    });
    assert_eq!(count(&app), 2);
    apply(&mut app, |ui| {
        ui.click(tool_id(SHELLS)).expect("the arrow beside it");
    });
    let items = app.shell_menu.clone().expect("menu");
    // Only the menu may name shells, for the click to find its item.
    for tab in app.active_tabs_mut().expect("tabs").iter_mut() {
        (tab.shell, tab.title) = ("one".to_owned(), "two".to_owned());
    }
    let other = items.iter().find(|item| item.command.is_some()).expect("another shell");
    apply(&mut app, |ui| {
        ui.click(other.name.as_str()).expect("menu item");
    });
    assert_eq!((count(&app), app.shell_menu.is_none()), (3, true));
    let program = std::path::PathBuf::from(&other.command.as_ref().expect("command").program);
    let name = super::super::tab_name::shell_name(&program.file_stem().expect("name").to_string_lossy());
    assert_eq!(app.active_tabs().expect("tabs").active().shell, name);
}

/// The menu with one more shell, whether or not this system has `sudo`.
fn with_admin_shell(app: &mut App) -> crate::shells::ShellCommand {
    let shell = crate::shells::ShellCommand { program: "/opt/nu".to_owned(), args: Vec::new() };
    let _ = app.update(Message::ToggleShellMenu);
    app.shell_menu.as_mut().expect("menu").push(super::super::shell_menu::ShellItem { name: "nu".to_owned(), command: Some(shell.clone()), admin: Some(shell.clone()) });
    shell
}

#[test]
fn the_shield_beside_a_shell_opens_it_as_an_administrator() {
    use super::super::shell_menu::admin_id;
    let mut app = app("cat");
    let shell = with_admin_shell(&mut app);
    // The message itself is not sent on: it would ask for this computer's password.
    let messages = collect(&app, |ui| {
        ui.click(admin_id("nu")).expect("the shield");
    });
    assert!(matches!(&messages[..], [Message::NewAdminTab(asked)] if *asked == shell), "{messages:?}");
    let messages = collect(&app, |ui| {
        ui.click("nu").expect("the shell itself");
    });
    assert!(matches!(&messages[..], [Message::NewTabWith(_)]), "{messages:?}");
}

#[cfg(not(windows))]
#[test]
fn only_windows_offers_an_administrator() {
    let mut app = app("cat");
    let _ = app.update(Message::ToggleShellMenu);
    assert!(app.shell_menu.as_ref().expect("menu").iter().all(|item| item.admin.is_none()));
}

#[test]
fn a_sandbox_opens_nothing_as_an_administrator() {
    let mut app = app("cat");
    app.workspaces[0].record.isolation = crate::sandbox::Isolation::Sandbox;
    let _ = app.update(Message::ToggleShellMenu);
    assert!(app.shell_menu.as_ref().expect("menu").iter().all(|item| item.admin.is_none()));
    let shell = crate::shells::ShellCommand { program: "sh".to_owned(), args: Vec::new() };
    let _ = app.update(Message::NewAdminTab(shell));
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 1);
}

#[test]
fn a_sudo_that_is_turned_off_leads_to_the_settings() {
    use super::super::shell_menu::WINDOWS_SETTINGS;
    use crate::sudo::Problem;
    let mut app = app("cat");
    for (problem, words, settings) in [(Problem::Off, "sudo is turned off in Windows.", true), (Problem::NotInline, "sudo is not set to run in the same window.", true), (Problem::Forbidden, "Ask the administrator of this computer.", false)] {
        app.sudo_problem = Some(problem);
        ui(&app).find(words).expect("the reason");
        assert_eq!(ui(&app).find(WINDOWS_SETTINGS).is_ok(), settings);
        let _ = app.update(Message::Escape);
        assert_eq!(app.sudo_problem, None);
    }
}

#[test]
fn the_menu_of_shells_closes_with_a_click_elsewhere_and_leads_to_the_settings() {
    let mut app = app("cat");
    let _ = app.update(Message::ToggleShellMenu);
    apply(&mut app, |ui| {
        ui.point_at(Point::new(700.0, 700.0));
        ui.simulate(iced_test::simulator::click());
    });
    assert!(app.shell_menu.is_none());
    let _ = app.update(Message::ToggleShellMenu);
    apply(&mut app, |ui| {
        ui.click(super::super::shell_menu::CHANGE_DEFAULT).expect("the last item");
    });
    assert!(app.shell_menu.is_none());
    assert_eq!(app.settings.as_ref().map(|dialog| dialog.section), Some(super::super::settings::Section::Shell));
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
    let (_, arguments) = bookmark.command(&Default::default());
    assert!(arguments.windows(2).any(|pair| pair[0] == "-i" && pair[1] == key.display().to_string()));
}

#[test]
fn a_key_folder_of_the_user_s_offers_its_keys_and_is_remembered() {
    let folder = crate::test_folder::test_folder("ssh-folder");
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
}

#[test]
fn ctrl_click_on_a_printed_path_asks_to_open_it() {
    use crate::terminal::paths::PrintedPath;
    let app = app_showing("printf 'error at src/main.rs:12:4\\n'; cat", "main.rs");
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
    use crate::app::usage_view::KEEP_AWAKE;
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

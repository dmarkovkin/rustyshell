//! Workspaces: starting, switching, removing, and surviving a restart.

use crate::app::level_menu::Place;
use super::*;
use crate::app::icons::tool_id;
use crate::app::top_bar::{ENVIRONMENT, FILES};
use std::time::{Duration, Instant};

pub(super) fn with_workspaces(names: &[&str]) -> App {
    let store = temporary_store();
    let directory = std::env::temp_dir();
    let workspaces = names
        .iter()
        .zip(1..)
        .map(|(name, id)| WorkspaceRecord {
            id,
            name: (*name).to_owned(),
            directory: directory.clone(),
            isolation: Isolation::Full,
            ..Default::default()
        })
        .collect();
    store.save(&SavedState { workspaces, ..SavedState::default() }).expect("save");
    App::new(Launch::default(), store)
}

fn workspace_names(app: &App) -> Vec<&str> {
    app.workspaces.iter().map(|workspace| workspace.record.name.as_str()).collect()
}

#[test]
fn only_the_opened_workspace_starts_a_shell() {
    let app = with_workspaces(&["one", "two"]);
    assert!(app.workspaces[0].tabs.is_some());
    assert!(app.workspaces[1].tabs.is_none());
}

#[test]
fn selecting_a_workspace_starts_it_in_its_folder() {
    let mut app = with_workspaces(&["one", "two"]);
    apply(&mut app, |ui| {
        ui.click("two").expect("workspace row");
    });
    assert_eq!(app.active, Some(1));
    assert!(app.workspaces[1].tabs.is_some());
}

#[test]
fn switching_workspaces_keeps_terminals_running() {
    let mut app = with_workspaces(&["one", "two"]);
    let _ = app.update(Message::SelectWorkspace(2));
    let _ = app.update(Message::SelectWorkspace(1));
    assert!(app.workspaces[0].tabs.is_some());
    assert!(app.workspaces[1].tabs.is_some());
}

#[test]
fn removing_a_running_workspace_asks_first() {
    let mut app = with_workspaces(&["one", "two"]);
    let _ = app.update(Message::RemoveWorkspace(1));
    assert_eq!(workspace_names(&app), ["one", "two"]);
    run(&mut app, Message::RemoveWorkspace(1));
    assert_eq!(workspace_names(&app), ["two"]);
    assert_eq!(app.active, Some(0));
}

#[test]
fn removing_a_stopped_workspace_needs_no_confirmation() {
    let mut app = with_workspaces(&["one", "two"]);
    let _ = app.update(Message::RemoveWorkspace(2));
    assert_eq!(workspace_names(&app), ["one"]);
}

#[test]
fn removing_the_last_workspace_leaves_a_usable_window() {
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::RemoveWorkspace(1));
    run(&mut app, Message::RemoveWorkspace(1));
    assert_eq!(app.active, None);
    let _ = ui(&app);
    assert_eq!(app.title(), super::super::APP_NAME);
}

/// A project folder of its own: the temporary folder itself holds the test's settings, which no
/// sandbox may see.
/// Where tests make projects that new workspaces sandbox. Windows keeps the temporary folder
/// in the profile's application data, which no sandbox may write to, so there it is the home.
fn projects_folder() -> std::path::PathBuf {
    if cfg!(windows) { crate::sandbox::real_home().expect("home").join("rustyshell-tests") } else { std::env::temp_dir() }
}

fn separate_project(label: &str) -> String {
    crate::test_folder::test_folder_in(&projects_folder(), label).display().to_string()
}

#[test]
fn adding_a_folder_creates_and_opens_a_workspace() {
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::StartAddWorkspace);
    let _ = app.update(Message::PathChanged(separate_project("add")));
    let _ = app.update(Message::SubmitWorkspace);
    assert!(app.add_form.is_none());
    assert_eq!(app.workspaces.len(), 2);
    assert_eq!(app.active, Some(1));
    assert!(app.workspaces[1].tabs.is_some());
}

#[test]
fn a_wrong_path_keeps_the_form_open_with_a_reason() {
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::StartAddWorkspace);
    let _ = app.update(Message::PathChanged("/no/such/folder".to_owned()));
    let _ = app.update(Message::SubmitWorkspace);
    assert!(app.add_form.as_ref().is_some_and(|form| form.error.is_some()));
    assert_eq!(app.workspaces.len(), 1);
}

#[test]
fn the_terminal_gets_no_keys_while_the_form_is_open() {
    let mut app = app("cat");
    let _ = app.update(Message::StartAddWorkspace);
    let messages = collect(&app, |ui| {
        ui.simulate([key("x", Code::KeyX, Modifiers::CTRL)]);
    });
    let typed = messages.iter().any(|message| matches!(message, Message::View(Action::Input(_))));
    assert!(!typed, "{messages:?}");
}

#[test]
fn workspaces_and_zoom_survive_a_restart() {
    let path = crate::test_folder::test_folder("restart").join("state.json");
    let directory = std::env::temp_dir();
    let saved = SavedState {
        workspaces: vec![
            WorkspaceRecord { id: 4, name: "a".to_owned(), directory: directory.clone(), isolation: Isolation::Sandbox, ..Default::default() },
            WorkspaceRecord { id: 9, name: "b".to_owned(), directory, isolation: Isolation::Full, ..Default::default() },
        ],
        ..SavedState::default()
    };
    Store::at(path.clone()).save(&saved).expect("save");
    let mut first = App::new(Launch::default(), Store::at(path.clone()));
    let _ = first.update(Message::SelectWorkspace(9));
    let _ = first.update(Message::View(Action::Shortcut(crate::terminal::input::Shortcut::ZoomIn)));
    drop(first);

    let second = App::new(Launch::default(), Store::at(path.clone()));
    assert_eq!(workspace_names(&second), ["a", "b"]);
    assert_eq!(second.active, Some(1));
    assert_eq!(second.font_size, 15.0);
}

#[test]
fn only_the_shown_terminal_wakes_the_window() {
    let mut app = with_workspaces(&["one", "two"]);
    let first = app.workspaces[0].tabs.as_ref().expect("tabs").active().id;
    let _ = app.update(Message::SelectWorkspace(2));
    let shown = app.active_terminal().expect("terminal").id();
    assert_ne!(first, shown);
    let visible = |terminal: &crate::terminal::Terminal| terminal.is_visible();
    assert!(!visible(&app.workspaces[0].tabs.as_ref().expect("tabs").active().terminal));
    assert!(visible(app.active_terminal().expect("terminal")));
}

#[test]
fn activity_in_a_hidden_tab_reaches_its_workspace() {
    let mut app = with_workspaces(&["one", "two"]);
    let hidden = app.workspaces[0].tabs.as_ref().expect("tabs").active().id;
    let _ = app.update(Message::SelectWorkspace(2));
    app.handle_terminal_event(TerminalEvent::Activity { id: hidden, busy: true });
    assert_eq!(app.workspaces[0].status(), Some(super::super::style::Status::Busy));
    app.handle_terminal_event(TerminalEvent::Activity { id: hidden, busy: false });
    assert_eq!(app.workspaces[0].status(), Some(super::super::style::Status::Idle));
}

fn project() -> std::path::PathBuf {
    // One folder further down, so what the tests put beside the project goes with it.
    let root = crate::test_folder::test_folder("panel").join("project");
    std::fs::create_dir(&root).expect("folder");
    std::fs::write(root.join("note.md"), "# Title").expect("file");
    root
}

fn with_project() -> App {
    let store = temporary_store();
    let record = WorkspaceRecord { id: 1, name: "p".to_owned(), directory: project(), isolation: Isolation::Full, ..Default::default() };
    let state = SavedState { workspaces: vec![record], ..SavedState::default() };
    store.save(&state).expect("save");
    App::new(Launch::default(), store)
}

#[test]
fn the_files_button_opens_the_panel() {
    let mut app = with_project();
    apply(&mut app, |ui| {
        ui.click(tool_id(FILES)).expect("files button");
    });
    assert!(app.files_open);
    assert!(app.workspaces[0].files.is_some());
    let _ = ui(&app);
}

#[test]
fn the_shortcut_toggles_the_panel() {
    let mut app = with_project();
    let toggle = Message::View(Action::Shortcut(crate::terminal::input::Shortcut::ToggleFiles));
    let _ = app.update(toggle.clone());
    assert!(app.files_open);
    let _ = app.update(toggle);
    assert!(!app.files_open);
}

#[test]
fn a_late_result_cannot_replace_a_newer_file() {
    use crate::preview::load::Content;
    let mut app = with_project();
    let _ = app.update(Message::ToggleFiles);
    app.workspaces[0].files.as_mut().expect("panel").viewer.request = 2;
    let stale = Content::Notice("old".to_owned());
    let _ = app.update(Message::FileLoaded { workspace: 1, request: 1, content: stale });
    assert!(app.workspaces[0].files.as_ref().expect("panel").viewer.content.is_none());
    let fresh = Content::Notice("new".to_owned());
    let _ = app.update(Message::FileLoaded { workspace: 1, request: 2, content: fresh });
    assert!(app.workspaces[0].files.as_ref().expect("panel").viewer.content.is_some());
}

#[test]
fn clicking_a_tree_row_starts_a_load() {
    let mut app = with_project();
    let _ = app.update(Message::ToggleFiles);
    let _ = app.update(Message::FileClicked(0));
    let panel = app.workspaces[0].files.as_ref().expect("panel");
    assert_eq!(panel.viewer.request, 1);
    assert!(panel.tree.selected().is_some_and(|path| path.ends_with("note.md")));
}

#[test]
fn a_clicked_folder_is_the_one_the_folder_tools_open() {
    let mut app = with_project();
    let root = app.workspaces[0].record.directory.clone();
    std::fs::create_dir_all(root.join("sub")).expect("sub");
    let _ = app.update(Message::ToggleFiles);
    let _ = app.update(Message::RefreshFiles);
    let panel = app.workspaces[0].files.as_ref().expect("panel");
    assert_eq!(panel.chosen_folder(), root.as_path(), "the workspace's folder, before any is clicked");
    // Folders come first.
    let _ = app.update(Message::FileClicked(0));
    let panel = app.workspaces[0].files.as_ref().expect("panel");
    assert_eq!(panel.chosen_folder(), root.join("sub").as_path());
    assert!(ui(&app).find(tool_id(super::super::file_panel::OPEN_FOLDER)).is_ok());
    assert!(ui(&app).find(tool_id("Open the folder in VS Code")).is_ok(), "the editor of the default list");
    let _ = app.update(Message::FileClicked(1));
    let panel = app.workspaces[0].files.as_ref().expect("panel");
    assert_eq!(panel.chosen_folder(), root.as_path(), "a file gives the workspace's folder back");
}

#[cfg(unix)]
#[test]
fn a_folder_opens_in_a_program_of_the_list() {
    use crate::opener::FolderProgram;
    use crate::shells::ShellCommand;
    let mut app = with_project();
    let root = app.workspaces[0].record.directory.clone();
    let marker = root.with_extension("opened");
    let _ = std::fs::remove_file(&marker);
    let script = format!("printf %s \"$0\" > '{}'", marker.display());
    let program = FolderProgram { name: "Mark".to_owned(), command: ShellCommand { program: "sh".to_owned(), args: vec!["-c".to_owned(), script] } };
    app.folder_programs = vec![program.clone(), FolderProgram { name: "Other".to_owned(), ..program }];
    let _ = app.update(Message::ToggleFiles);
    let _ = app.update(Message::ToggleOpenMenu);
    assert!(app.workspaces[0].files.as_ref().expect("panel").open_menu, "two programs are offered in a menu");
    assert!(ui(&app).find("Other").is_ok());
    let _ = app.update(Message::OpenFolderIn(0));
    assert!(!app.workspaces[0].files.as_ref().expect("panel").open_menu);
    assert_eq!(app.notice, None);
    let canonical = std::fs::canonicalize(&root).expect("root");
    wait_until("the program", || std::fs::read_to_string(&marker).is_ok_and(|text| text == canonical.display().to_string()));
    app.folder_programs.truncate(1);
    let _ = std::fs::remove_file(&marker);
    let _ = app.update(Message::ToggleOpenMenu);
    assert!(!app.workspaces[0].files.as_ref().expect("panel").open_menu, "one program opens at once");
    wait_until("the program again", || marker.exists());
    let _ = std::fs::remove_file(&marker);
}

#[test]
fn a_missing_editor_is_told() {
    use crate::opener::FolderProgram;
    let mut app = with_project();
    app.folder_programs = vec![FolderProgram::parse("Nope = rustyshell-no-such-editor").expect("program")];
    let _ = app.update(Message::ToggleFiles);
    let _ = app.update(Message::ToggleOpenMenu);
    assert!(app.notice.as_ref().is_some_and(|notice| notice.contains("not found")), "{:?}", app.notice);
}

#[test]
fn each_workspace_keeps_its_own_panel() {
    let mut app = with_workspaces(&["one", "two"]);
    let _ = app.update(Message::ToggleFiles);
    let _ = app.update(Message::SelectWorkspace(2));
    assert!(app.workspaces[0].files.is_some());
    assert!(app.workspaces[1].files.is_some());
}

#[cfg(target_os = "linux")]
fn screen_of(app: &App) -> String {
    screen(app)
}

#[test]
fn the_icon_opens_a_menu_and_changes_nothing_by_itself() {
    let mut app = with_project();
    let _ = app.update(Message::ToggleLevelMenu(1, Place::TopBar));
    assert_eq!(app.level_menu.map(|menu| menu.workspace), Some(1));
    assert_eq!(app.workspaces[0].record.isolation, Isolation::Full);
    assert!(app.keyboard_is_free());
    let _ = app.update(Message::ToggleLevelMenu(1, Place::TopBar));
    assert_eq!(app.level_menu, None);
}

#[cfg(target_os = "linux")]
#[test]
fn choosing_a_level_in_the_menu_restarts_the_terminals() {
    let mut app = with_project();
    let first = app.active_terminal().expect("terminal").id();
    let _ = app.update(Message::ToggleLevelMenu(1, Place::TopBar));
    apply_and_run(&mut app, |ui| {
        ui.click("Offline").expect("menu item");
    });
    assert_eq!(app.active_terminal().expect("terminal").id(), first, "the question comes first");
    apply_and_run(&mut app, |ui| {
        ui.click("Change").expect("the button that agrees");
    });
    assert_eq!(app.workspaces[0].record.isolation, Isolation::Offline, "{:?}", app.notice);
    assert_eq!(app.level_menu, None);
    assert_ne!(app.active_terminal().expect("terminal").id(), first);
}

#[test]
fn a_change_of_level_asks_before_it_closes_terminals() {
    let mut app = with_project();
    let first = app.active_terminal().expect("terminal").id();
    let choose = Message::SetIsolation { workspace: 1, level: Isolation::Offline };
    let _ = app.update(choose.clone());
    assert!(!app.keyboard_is_free(), "the question owns the keyboard");
    assert!(ui(&app).find("Change the level to Offline?").is_ok());
    assert!(ui(&app).find("1 terminal is open.").is_ok());
    apply(&mut app, |ui| {
        ui.click("Cancel").expect("cancel button");
    });
    assert_eq!((app.level_change, app.workspaces[0].record.isolation), (None, Isolation::Full));
    assert_eq!(app.active_terminal().expect("terminal").id(), first);
    // Agreeing starts a sandbox, which not every system the tests run on has.
    if cfg!(target_os = "linux") {
        let _ = app.update(choose);
        run(&mut app, Message::Enter { run: false });
        assert_eq!((app.level_change, app.workspaces[0].record.isolation), (None, Isolation::Offline));
    }
}

#[test]
fn a_change_of_level_without_terminals_does_not_ask() {
    let mut app = with_project();
    let id = app.active_terminal().expect("terminal").id();
    app.close_tab(id);
    assert!(app.workspaces[0].tabs.is_none());
    run(&mut app, Message::SetIsolation { workspace: 1, level: Isolation::Offline });
    assert_eq!((app.level_change, app.workspaces[0].record.isolation), (None, Isolation::Offline));
}

#[test]
fn choosing_the_current_level_keeps_the_terminals() {
    let mut app = with_project();
    let first = app.active_terminal().expect("terminal").id();
    let _ = app.update(Message::SetIsolation { workspace: 1, level: Isolation::Full });
    assert_eq!(app.active_terminal().expect("terminal").id(), first);
}

#[test]
fn the_menu_opens_below_the_shield_that_was_pressed_and_closes_with_a_click_elsewhere() {
    let mut app = with_workspaces(&["one", "two"]);
    let warning = |app: &App| ui(app).find("Changing closes its terminals.").map(|found| found.bounds());
    for (place, in_sidebar) in [(Place::TopBar, false), (Place::Sidebar, true)] {
        let _ = app.update(Message::ToggleLevelMenu(1, place));
        let bounds = warning(&app).expect("the menu");
        assert_eq!(bounds.x < SIDEBAR_WIDTH, in_sidebar, "{place:?} {bounds:?}");
        assert!(bounds.y < 400.0, "{bounds:?}");
        apply(&mut app, |ui| {
            ui.point_at(Point::new(900.0, 700.0));
            ui.simulate(iced_test::simulator::click());
        });
        assert_eq!(app.level_menu, None);
    }
    // The top bar has no shield of a workspace that is not on screen.
    let _ = app.update(Message::ToggleLevelMenu(2, Place::TopBar));
    assert!(app.workspaces[1].tabs.is_none());
    assert!(app.popup().is_some_and(|(_, place)| place == Place::Sidebar));
}

#[cfg(target_os = "linux")]
#[test]
fn the_access_settings_open_where_the_menu_was() {
    let mut app = with_project();
    app.workspaces[0].record.isolation = Isolation::Sandbox;
    for place in [Place::TopBar, Place::Sidebar] {
        let _ = app.update(Message::ToggleLevelMenu(1, place));
        apply(&mut app, |ui| {
            ui.click("Access…").expect("the access item");
        });
        assert!(app.popup().is_some_and(|(_, at)| at == place));
        assert!(ui(&app).find("Docker").is_ok());
        let _ = app.update(Message::Escape);
        assert!(app.access_dialog.is_none());
    }
}

#[test]
fn a_click_beside_the_window_that_adds_a_bookmark_closes_it() {
    let mut app = with_workspaces(&["one", "two"]);
    let _ = app.update(Message::StartAddSsh);
    assert!(ui(&app).find("Passwords are never saved.").is_ok());
    apply(&mut app, |ui| {
        ui.click("two").expect("a workspace beside the window");
    });
    assert!(app.ssh_form.is_none());
    assert_eq!(app.active, Some(0), "the click does nothing else");
}

#[test]
fn a_running_workspace_warns_in_the_menu() {
    let mut app = with_project();
    let _ = app.update(Message::ToggleLevelMenu(1, Place::TopBar));
    assert!(ui(&app).find("Changing closes its terminals.").is_ok());
}

#[test]
fn a_new_workspace_is_sandboxed_unless_the_form_says_otherwise() {
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::StartAddWorkspace);
    assert_eq!(app.add_form.as_ref().expect("form").isolation, Isolation::for_new_workspace());
    let _ = app.update(Message::PathChanged(separate_project("default")));
    let _ = app.update(Message::SubmitWorkspace);
    assert_eq!(app.workspaces[1].record.isolation, Isolation::for_new_workspace());
}

// Elsewhere there is one level, and the form offers no choice.
#[cfg(target_os = "linux")]
#[test]
fn the_form_can_choose_another_level() {
    let mut app = with_workspaces(&["one"]);
    // So the word is only in the form, and not in the top bar too.
    app.workspaces[0].record.isolation = Isolation::Offline;
    let _ = app.update(Message::StartAddWorkspace);
    apply(&mut app, |ui| {
        ui.click("Full").expect("level button");
    });
    let _ = app.update(Message::PathChanged(project().display().to_string()));
    let _ = app.update(Message::SubmitWorkspace);
    assert_eq!(app.workspaces[1].record.isolation, Isolation::Full);
}

#[cfg(target_os = "linux")]
#[test]
fn the_form_refuses_to_sandbox_a_folder_holding_the_home() {
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::StartAddWorkspace);
    let _ = app.update(Message::PathChanged("/".to_owned()));
    let _ = app.update(Message::SubmitWorkspace);
    assert!(app.add_form.as_ref().is_some_and(|form| form.error.is_some()));
    assert_eq!(app.workspaces.len(), 1);
}

#[cfg(not(target_os = "linux"))]
#[test]
fn sandboxes_are_refused_where_they_cannot_run() {
    if Isolation::available().contains(&Isolation::Sandbox) {
        return;
    }
    let mut app = with_project();
    let _ = app.update(Message::ToggleLevelMenu(1, Place::TopBar));
    assert!(ui(&app).find("Sandbox").is_err(), "the menu offers only what runs here");
    run(&mut app, Message::SetIsolation { workspace: 1, level: Isolation::Sandbox });
    run(&mut app, Message::ConfirmLevel);
    assert!(app.workspaces[0].tabs.is_none(), "never falls back to an unisolated terminal");
    assert!(app.workspaces[0].error.as_deref().is_some_and(|error| error.contains("sandboxes")));
}

#[cfg(target_os = "linux")]
#[test]
fn a_sandboxed_workspace_really_runs_in_a_sandbox() {
    let mut app = with_project();
    app.workspaces[0].record.isolation = Isolation::Offline;
    let script = "cat /proc/sys/kernel/hostname; sleep 5";
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), script.to_owned()]);
    app.open_terminal(Launch { program: Some(program), directory: None, env: Vec::new() });
    wait_for(&app, "sandbox");
    assert!(screen_of(&app).contains("sandbox"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_sandbox_that_cannot_start_opens_no_terminal() {
    let store = temporary_store();
    let record = WorkspaceRecord {
        id: 1,
        name: "root".to_owned(),
        directory: std::path::PathBuf::from("/"),
        isolation: Isolation::Sandbox,
        ..Default::default()
    };
    let state = SavedState { workspaces: vec![record], ..SavedState::default() };
    store.save(&state).expect("save");
    let app = App::new(Launch::default(), store);
    assert!(app.workspaces[0].tabs.is_none());
    assert!(app.workspaces[0].error.as_deref().is_some_and(|error| error.contains("home")));
    let _ = ui(&app);
}

#[test]
fn workspace_ids_are_never_reused() {
    let mut app = with_workspaces(&["one", "two"]);
    let _ = app.update(Message::RemoveWorkspace(2));
    let _ = app.update(Message::StartAddWorkspace);
    let _ = app.update(Message::PathChanged(separate_project("ids")));
    let _ = app.update(Message::SubmitWorkspace);
    assert_eq!(app.workspaces[1].record.id, 3);
}

fn with_text_file(text: &str) -> App {
    let mut app = with_project();
    let _ = app.update(Message::ToggleFiles);
    let lines: Vec<crate::preview::Line> =
        text.lines().map(|line| crate::preview::Line::plain(line, crate::preview::PLAIN)).collect();
    let panel = app.workspaces[0].files.as_mut().expect("panel");
    panel.viewer.content = Some(crate::preview::load::Content::Text(std::sync::Arc::new(lines)));
    app
}

fn search_state(app: &App) -> &super::super::file_panel::Search {
    let panel = app.workspaces[0].files.as_ref().expect("panel");
    panel.viewer.search.as_ref().expect("search")
}

#[test]
fn search_steps_through_matches_and_wraps() {
    let mut app = with_text_file("one\ntwo one\nthree");
    let _ = app.update(Message::ToggleSearch);
    let _ = app.update(Message::SearchChanged("one".to_owned()));
    assert_eq!(search_state(&app).matches.len(), 2);
    let _ = app.update(Message::SearchNext);
    assert_eq!(search_state(&app).current, 1);
    let _ = app.update(Message::SearchNext);
    assert_eq!(search_state(&app).current, 0);
    let _ = app.update(Message::SearchPrevious);
    assert_eq!(search_state(&app).current, 1);
    let _ = ui(&app);
}

#[test]
fn search_takes_the_keyboard_and_escape_returns_it() {
    let mut app = with_text_file("one");
    let _ = app.update(Message::ToggleSearch);
    assert!(!app.keyboard_is_free());
    let _ = app.update(Message::Escape);
    assert!(app.keyboard_is_free());
}

#[test]
fn the_search_shortcut_opens_the_bar() {
    let mut app = with_text_file("one");
    let shortcut = crate::terminal::input::Shortcut::Search;
    let _ = app.update(Message::View(Action::Shortcut(shortcut)));
    assert!(app.workspaces[0].files.as_ref().expect("panel").viewer.search.is_some());
}

#[test]
fn clicking_the_terminal_ends_the_search() {
    let mut app = with_text_file("one");
    let _ = app.update(Message::ToggleSearch);
    let _ = app.update(Message::View(Action::Focus));
    assert!(app.keyboard_is_free());
}

#[test]
fn opening_another_file_ends_the_search() {
    let mut app = with_text_file("one");
    let _ = app.update(Message::ToggleSearch);
    let _ = app.update(Message::FileClicked(0));
    assert!(app.workspaces[0].files.as_ref().expect("panel").viewer.search.is_none());
}

#[test]
fn images_and_notices_have_no_search() {
    let mut app = with_project();
    let _ = app.update(Message::ToggleFiles);
    let _ = app.update(Message::ToggleSearch);
    assert!(app.workspaces[0].files.as_ref().expect("panel").viewer.search.is_none());
}

#[test]
fn tab_completes_the_path_in_the_form() {
    let root = project();
    std::fs::create_dir_all(root.join("alpha-one")).expect("folder");
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::StartAddWorkspace);
    let _ = app.update(Message::PathChanged(format!("{}/alp", root.display())));
    assert_eq!(app.add_form.as_ref().expect("form").suggestions.len(), 1);
    let _ = app.update(Message::CompletePath);
    assert_eq!(app.add_form.as_ref().expect("form").path, format!("{}/alpha-one/", root.display()));
}

#[test]
fn tab_takes_the_top_suggestion_and_the_arrows_choose_another() {
    let root = project();
    for name in ["beta-one", "beta-two", "beta-three"] {
        std::fs::create_dir_all(root.join(name)).expect("folder");
    }
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::StartAddWorkspace);
    let _ = app.update(Message::PathChanged(format!("{}/bet", root.display())));
    let _ = app.update(Message::CompletePath);
    assert_eq!(app.add_form.as_ref().expect("form").path, format!("{}/beta-one/", root.display()));

    let _ = app.update(Message::PathChanged(format!("{}/bet", root.display())));
    let _ = app.update(Message::StepSelection(1));
    let _ = app.update(Message::StepSelection(1));
    let _ = app.update(Message::CompletePath);
    assert_eq!(app.add_form.as_ref().expect("form").path, format!("{}/beta-two/", root.display()));

    // Up from the top wraps to the bottom.
    let _ = app.update(Message::PathChanged(format!("{}/bet", root.display())));
    let _ = app.update(Message::StepSelection(-1));
    assert_eq!(app.add_form.as_ref().expect("form").selected, 2);
}

#[test]
fn a_picked_folder_fills_the_form_and_cancel_keeps_it() {
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::StartAddWorkspace);
    let _ = app.update(Message::FolderPicked(Ok(Some(std::path::PathBuf::from("/tmp")))));
    assert_eq!(app.add_form.as_ref().expect("form").path, "/tmp");
    let _ = app.update(Message::FolderPicked(Ok(None)));
    assert_eq!(app.add_form.as_ref().expect("form").path, "/tmp");
    let _ = app.update(Message::FolderPicked(Err("no picker".to_owned())));
    assert!(app.add_form.as_ref().expect("form").error.is_some());
}

fn add_bookmark(app: &mut App, target: &str) {
    let _ = app.update(Message::StartAddSsh);
    let _ = app.update(Message::SshTargetChanged(target.to_owned()));
    let _ = app.update(Message::SubmitSsh);
}

#[test]
fn a_bookmark_runs_outside_any_sandbox_and_opens_a_tab() {
    let mut app = with_workspaces(&["one"]);
    add_bookmark(&mut app, "me@127.0.0.1:1");
    let bookmark = &app.workspaces[1];
    assert_eq!(bookmark.record.isolation, Isolation::Full);
    assert_eq!(bookmark.record.name, "me@127.0.0.1:1");
    assert!(bookmark.tabs.is_some());
    let _ = ui(&app);
}

#[test]
fn a_dangerous_target_is_refused_in_the_form() {
    let mut app = with_workspaces(&["one"]);
    add_bookmark(&mut app, "-oProxyCommand=touch x");
    assert_eq!(app.workspaces.len(), 1);
    assert!(app.ssh_form.as_ref().is_some_and(|form| form.error.is_some()));
}

#[test]
fn bookmarks_survive_a_restart_without_connecting() {
    let path = crate::test_folder::test_folder("bookmark").join("state.json");
    let mut first = App::new(Launch::default(), Store::at(path.clone()));
    add_bookmark(&mut first, "me@127.0.0.1:1");
    drop(first);
    let second = App::new(Launch::default(), Store::at(path.clone()));
    let saved = second.workspaces.iter().find(|item| item.record.ssh.is_some()).expect("bookmark");
    assert!(saved.tabs.is_none());
    assert!(!std::fs::read_to_string(&path).expect("state").contains("password"));
}

#[test]
fn a_bookmark_has_no_panel_of_local_files() {
    let mut app = with_workspaces(&["one"]);
    add_bookmark(&mut app, "me@127.0.0.1:1");
    let _ = app.update(Message::ToggleFiles);
    assert!(app.workspaces[1].files.is_none());
    let _ = ui(&app);
}

#[test]
fn the_path_input_stays_put_while_suggestions_appear() {
    let root = project();
    std::fs::create_dir_all(root.join("alpha")).expect("folder");
    let mut app = with_workspaces(&["one"]);
    let _ = app.update(Message::StartAddWorkspace);
    let place = |app: &App| {
        let mut view = ui(app);
        let input = view.find(iced::widget::Id::new("workspace-path")).expect("input").bounds();
        let create = view.find("Create").expect("create").bounds();
        let cancel = view.find("Cancel").expect("cancel").bounds();
        (input.y, create.y, cancel.y)
    };
    let before = place(&app);
    let _ = app.update(Message::PathChanged(format!("{}/", root.display())));
    assert!(!app.add_form.as_ref().expect("form").suggestions.is_empty());
    assert_eq!(before, place(&app), "the input and its buttons stay put");
}

#[test]
fn bookmarks_follow_the_workspaces() {
    let mut app = with_workspaces(&["one", "two"]);
    add_bookmark(&mut app, "me@127.0.0.1:1");
    let mut view = ui(&app);
    let last = view.find("two").expect("the last workspace").bounds();
    let heading = view.find("SSH").expect("bookmark heading").bounds();
    assert!(heading.y > last.y && heading.y < last.y + 80.0, "{last:?} {heading:?}");
}

#[test]
fn a_folded_workspace_hides_its_terminals_and_stays_so() {
    let mut app = with_workspaces(&["one"]);
    app.active_tabs_mut().expect("tabs").active_mut().title = "server".to_owned();
    let listed = |app: &App| {
        // The top bar names the shown terminal too, so only what lies in the sidebar counts.
        ui(app).find("server").is_ok_and(|found| found.bounds().x < SIDEBAR_WIDTH)
    };
    assert!(listed(&app));
    let _ = app.update(Message::ToggleCollapsed(1));
    assert!(!listed(&app));
    assert!(app.store.load().workspaces[0].collapsed);
    let _ = app.update(Message::ToggleCollapsed(1));
    assert!(listed(&app));
}

#[test]
fn removing_a_bookmark_asks_first_even_when_disconnected() {
    let mut app = with_workspaces(&["one"]);
    add_bookmark(&mut app, "me@127.0.0.1:1");
    let id = app.workspaces[1].record.id;
    app.workspaces[1].tabs = None;
    let _ = app.update(Message::RemoveWorkspace(id));
    assert_eq!(app.workspaces.len(), 2);
    assert_eq!(app.confirming_removal, Some(id));
    let _ = app.update(Message::RemoveWorkspace(id));
    assert_eq!(app.workspaces.len(), 1);
}

#[test]
fn choosing_something_else_cancels_the_question() {
    let mut app = with_workspaces(&["one"]);
    add_bookmark(&mut app, "me@127.0.0.1:1");
    let id = app.workspaces[1].record.id;
    let _ = app.update(Message::RemoveWorkspace(id));
    let _ = app.update(Message::SelectWorkspace(1));
    let _ = app.update(Message::RemoveWorkspace(id));
    assert_eq!(app.workspaces.len(), 2);
}

fn add_variable(app: &mut App, text: &str) {
    let _ = app.update(Message::EnvInputChanged(text.to_owned()));
    let _ = app.update(Message::AddVariable);
}

#[test]
fn a_workspace_passes_its_variables_to_new_terminals() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    add_variable(&mut app, "RUSTY_PLAIN=from-settings");
    let _ = app.update(Message::Escape);
    let script = "echo \"got:$RUSTY_PLAIN\"; sleep 5";
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), script.to_owned()]);
    app.open_terminal(Launch { program: Some(program), directory: None, env: Vec::new() });
    wait_for(&app, "got:from-settings");
}

#[test]
fn a_reference_takes_its_value_at_launch_and_saves_only_the_name() {
    let path = crate::test_folder::test_folder("env").join("state.json");
    let mut app = App::new(Launch::default(), Store::at(path.clone()));
    let _ = app.update(Message::OpenEnvDialog);
    // Cargo sets it for every test, and only the application has it, so the terminal reads it there.
    add_variable(&mut app, "COPIED=$CARGO_PKG_VERSION");
    let script = "echo \"got:${#COPIED}\"; sleep 5";
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), script.to_owned()]);
    let _ = app.update(Message::Escape);
    app.workspaces[0].record.isolation = Isolation::Full;
    app.open_terminal(Launch { program: Some(program), directory: None, env: Vec::new() });
    let length = env!("CARGO_PKG_VERSION").len();
    wait_for(&app, &format!("got:{length}"));
    // The state is written on a thread of its own.
    app.store.saves().flush();
    let saved = std::fs::read_to_string(&path).expect("state");
    assert!(saved.contains("\"from\": \"CARGO_PKG_VERSION\""));
    assert!(!saved.contains(env!("CARGO_PKG_VERSION")));
}

/// Unix paths and separators; the Windows sandbox has tests of its own.
#[cfg(unix)]
#[test]
fn a_variable_extends_the_path_a_terminal_gets() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    add_variable(&mut app, "PATH=$PATH:/opt/rusty-extra");
    add_variable(&mut app, "RUSTY_SEEN=[$RUSTY_NOT_SET_ANYWHERE]");
    let _ = app.update(Message::Escape);
    let script = "echo \"got:${PATH##*:}:${#PATH}:${RUSTY_SEEN-unset}\"; sleep 5";
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), script.to_owned()]);
    app.open_terminal(Launch { program: Some(program), directory: None, env: Vec::new() });
    wait_for(&app, "got:/opt/rusty-extra:");
    wait_for(&app, ":unset");
}

#[cfg(unix)]
#[test]
fn a_folder_the_sandbox_does_not_show_is_pointed_out() {
    let mut app = with_project();
    app.workspaces[0].record.isolation = Isolation::Sandbox;
    let _ = app.update(Message::OpenEnvDialog);
    add_variable(&mut app, "PATH=$PATH:/usr/lib/rusty:/srv/rusty-hidden/bin");
    let hidden = crate::app::env_dialog::hidden_folders(&app.workspaces[0], &app.workspaces[0].record.env[0], &[]);
    assert_eq!(hidden, ["/srv/rusty-hidden/bin"]);
    assert!(ui(&app).find("Not seen in the sandbox: /srv/rusty-hidden/bin. Share it in Settings, under Sandboxes.").is_ok());
    let shared = [std::path::PathBuf::from("/srv/rusty-hidden")];
    assert!(crate::app::env_dialog::hidden_folders(&app.workspaces[0], &app.workspaces[0].record.env[0], &shared).is_empty());
    app.workspaces[0].record.isolation = Isolation::Full;
    assert!(crate::app::env_dialog::hidden_folders(&app.workspaces[0], &app.workspaces[0].record.env[0], &[]).is_empty(), "everything is seen outside");
}

#[test]
fn a_reference_to_an_earlier_variable_is_set() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    add_variable(&mut app, "RUSTY_FIRST=1");
    add_variable(&mut app, "RUSTY_SECOND=${RUSTY_FIRST}0");
    assert!(ui(&app).find("not set").is_err());
    add_variable(&mut app, "RUSTY_THIRD=$RUSTY_NOT_SET_ANYWHERE/x");
    assert!(ui(&app).find("not set").is_ok());
}

#[test]
fn a_new_value_replaces_the_old_one() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    add_variable(&mut app, "A=1");
    add_variable(&mut app, "A=2");
    assert_eq!(app.workspaces[0].record.env.len(), 1);
    assert_eq!(app.workspaces[0].record.env[0].to_string(), "A=2");
}

#[test]
fn a_wrong_line_shows_why_and_keeps_the_text() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    add_variable(&mut app, "not valid");
    assert!(app.env_input.error.is_some());
    assert_eq!(app.env_input.text, "not valid");
    assert!(app.workspaces[0].record.env.is_empty());
    let _ = ui(&app);
}

#[test]
fn a_variable_can_be_removed() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    add_variable(&mut app, "A=1");
    let _ = app.update(Message::RemoveVariable { workspace: 1, name: "A".to_owned() });
    assert!(app.workspaces[0].record.env.is_empty());
}

#[test]
fn the_env_button_opens_a_window_that_takes_the_keyboard() {
    let mut app = with_project();
    apply(&mut app, |ui| {
        ui.click(tool_id(ENVIRONMENT)).expect("env button");
    });
    assert_eq!(app.env_dialog, Some(1));
    assert!(!app.keyboard_is_free());
    let _ = app.update(Message::Escape);
    assert_eq!(app.env_dialog, None);
    assert!(app.keyboard_is_free());
}

#[test]
fn a_click_outside_the_window_closes_it() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    apply(&mut app, |ui| {
        // Clear of the window's edges, which resize it when the application draws its frame.
        ui.point_at(Point::new(40.0, 40.0));
        ui.simulate([press(Button::Left), release(Button::Left)]);
    });
    assert_eq!(app.env_dialog, None);
}

#[test]
fn clicks_do_not_reach_what_is_under_the_window() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    let messages = collect(&app, |ui| {
        ui.point_at(cell_center(2, 2));
        ui.simulate([press(Button::Left), release(Button::Left)]);
    });
    let reached = messages.iter().any(|message| {
        matches!(message, Message::View(Action::Focus | Action::Input(_) | Action::Send(_)))
    });
    assert!(!reached, "{messages:?}");
}

#[test]
fn a_stopped_workspace_can_still_edit_its_environment() {
    let mut app = with_project();
    let id = app.active_tabs().expect("tabs").active().id;
    run(&mut app, Message::CloseTab(id));
    assert!(app.notice.is_none(), "{:?}", app.notice);
    apply(&mut app, |ui| {
        ui.click("Environment").expect("env button");
    });
    assert_eq!(app.env_dialog, Some(1));
}

#[test]
fn a_bookmark_has_no_environment() {
    let mut app = with_workspaces(&["one"]);
    add_bookmark(&mut app, "me@127.0.0.1:1");
    let mut view = ui(&app);
    assert!(view.find(tool_id(ENVIRONMENT)).is_err() && view.find("Environment").is_err());
}

#[test]
fn clicking_the_terminal_closes_the_settings() {
    let mut app = with_project();
    let _ = app.update(Message::OpenEnvDialog);
    let _ = app.update(Message::View(Action::Focus));
    assert!(app.keyboard_is_free());
}

fn repository() -> std::path::PathBuf {
    let root = project();
    let git = |arguments: &[&str]| {
        let status = std::process::Command::new("git").args(arguments).current_dir(&root).output().expect("git");
        assert!(status.status.success(), "{arguments:?}");
    };
    git(&["init", "-q", "-b", "trunk"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "first commit"]);
    std::fs::write(root.join("changed.txt"), "x").expect("file");
    root
}

pub(super) fn with_repository(isolation: Isolation) -> App {
    let store = temporary_store();
    let record = WorkspaceRecord { id: 1, name: "repo".to_owned(), directory: repository(), isolation, ..Default::default() };
    store.save(&SavedState { workspaces: vec![record], ..SavedState::default() }).expect("save");
    if isolation != Isolation::Full {
        // In a home without this folder fish spends its first seconds reading every manual page.
        let completions = store.private_home(1, isolation).join(".cache/fish/generated_completions");
        std::fs::create_dir_all(completions).expect("folder");
    }
    App::new(Launch::default(), store)
}

fn run_now(app: &App, arguments: Vec<String>) -> Result<String, String> {
    crate::git::run(app.git_command(0, arguments).expect("command"))
}

#[test]
fn a_repository_reports_its_branch_and_changes() {
    let app = with_repository(Isolation::Full);
    let status = crate::git::parse_status(&run_now(&app, crate::git::status_arguments()).expect("status")).expect("parsed");
    assert_eq!(status.branch, "trunk");
    // The project holds an untracked note and a changed file.
    assert_eq!(status.changed, 2);
}

#[test]
fn the_history_lists_commits() {
    let app = with_repository(Isolation::Full);
    let scope = crate::graph::Scope::default();
    let commits = crate::graph::parse(&run_now(&app, crate::git::graph_arguments(scope)).expect("log"), scope);
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].subject, "first commit");
}

#[test]
fn a_plain_folder_is_not_a_repository() {
    let app = with_project();
    assert!(run_now(&app, crate::git::status_arguments()).is_err());
}

/// Plants a command that a plain `git status` runs, and says where it would leave its mark.
fn hostile_repository(app: &App) -> std::path::PathBuf {
    let root = app.workspaces[0].record.directory.clone();
    let outside = root.with_extension("pwned");
    let hook = format!("touch '{}' #", outside.display());
    let status = std::process::Command::new("git").args(["config", "core.fsmonitor", &hook]).current_dir(&root).status();
    assert!(status.expect("git").success());
    outside
}

/// The status query without the option that turns the monitor off, so only isolation protects.
fn unprotected_status() -> Vec<String> {
    vec!["status".to_owned(), "--porcelain=v2".to_owned()]
}

#[test]
fn the_attack_works_without_a_sandbox() {
    let app = with_repository(Isolation::Full);
    let outside = hostile_repository(&app);
    let _ = run_now(&app, unprotected_status());
    assert!(outside.exists(), "the control attack must succeed, or the next test proves nothing");
}

#[cfg(target_os = "linux")]
#[test]
fn a_sandboxed_repository_cannot_run_commands_outside() {
    let app = with_repository(Isolation::Offline);
    let outside = hostile_repository(&app);
    let _ = run_now(&app, unprotected_status());
    assert!(!outside.exists(), "a repository ran a command outside its sandbox");
}

#[test]
fn the_real_query_turns_the_monitor_off_even_without_a_sandbox() {
    let app = with_repository(Isolation::Full);
    let outside = hostile_repository(&app);
    let _ = run_now(&app, crate::git::status_arguments());
    assert!(!outside.exists());
}

#[test]
fn the_git_view_shows_actions_for_a_repository() {
    let mut app = with_repository(Isolation::Full);
    let _ = app.update(Message::ToggleFiles);
    app.workspaces[0].git = crate::git::parse_status("# branch.head trunk\n");
    let _ = app.update(Message::SetPanelMode(super::super::file_panel::PanelMode::Git));
    let mut view = ui(&app);
    assert!(view.find(tool_id("Commit")).is_ok());
    assert!(view.find(tool_id("SSH keys of the sandbox")).is_err(), "full access uses the real keys");
}

#[test]
fn the_top_bar_has_the_repository_s_buttons_whatever_the_panel_shows() {
    use super::super::file_panel::PanelMode;
    use super::super::top_bar::{BRANCHES, OPEN_TERMINAL, PULL, PUSH};
    let mut app = with_repository(Isolation::Full);
    app.workspaces[0].git = crate::git::parse_status("# branch.head trunk\n# branch.upstream origin/trunk\n# branch.ab +17 -4\n");
    let check = |app: &App| {
        let mut view = ui(app);
        let mut left = |name: &'static str| view.find(tool_id(name)).expect(name).bounds().x;
        let places = [left(OPEN_TERMINAL), left(BRANCHES), left(PULL), left(PUSH)];
        assert!(places.is_sorted(), "{places:?}");
        assert!(view.find("17").is_ok() && view.find("4").is_ok(), "the commits to push and to pull");
        places
    };
    let closed = check(&app);
    let _ = app.update(Message::ToggleFiles);
    for mode in [PanelMode::Files, PanelMode::Git] {
        let _ = app.update(Message::SetPanelMode(mode));
        assert_eq!(check(&app), closed, "they stay where they are");
    }
    // An offline workspace has no network to pull over.
    app.workspaces[0].record.isolation = Isolation::Offline;
    let mut view = ui(&app);
    assert!(view.find(tool_id(BRANCHES)).is_ok());
    assert!(view.find(tool_id(PULL)).is_err() && view.find(tool_id(PUSH)).is_err());
}

#[test]
fn a_narrow_window_keeps_the_buttons_and_drops_words() {
    use super::super::top_bar::{BRANCHES, OPEN_TERMINAL, PUSH};
    use super::super::window_frame::CLOSE_WINDOW;
    let mut app = with_repository(Isolation::Full);
    app.own_frame = Some(true);
    app.workspaces[0].git = crate::git::parse_status("# branch.head a-long-name-of-a-branch\n# branch.upstream origin/x\n# branch.ab +12 -34\n1 .M N... a\n");
    for width in (690..1200).step_by(10) {
        let width = width as f32;
        let mut view: Simulator<'_, Message, Theme, Renderer> = Simulator::with_size(iced::Settings::default(), (width, 600.0), app.view());
        for id in [tool_id(OPEN_TERMINAL), tool_id(BRANCHES), tool_id(PUSH), iced::widget::Id::new(CLOSE_WINDOW)] {
            let bounds = view.find(id.clone()).expect("a button").bounds();
            assert!(bounds.x > SIDEBAR_WIDTH && bounds.width > 20.0 && bounds.x + bounds.width <= width, "{width}: {id:?} {bounds:?}");
        }
        assert_eq!(view.find("Full").is_ok(), width >= SIDEBAR_WIDTH + 730.0, "{width}: the level's word");
    }
}

#[test]
fn a_push_is_asked_about_first() {
    let mut app = with_repository(Isolation::Full);
    app.workspaces[0].git = crate::git::parse_status("# branch.head trunk\n# branch.upstream origin/trunk\n# branch.ab +2 -1\n1 .M N... a\n");
    let tabs = |app: &App| app.active_tabs().expect("tabs").iter().count();
    let before = tabs(&app);
    apply(&mut app, |ui| {
        ui.click(tool_id("Push")).expect("the button in the top bar");
    });
    assert!(!app.keyboard_is_free(), "the question owns the keyboard");
    let mut view = ui(&app);
    assert!(view.find("Push trunk?").is_ok());
    assert!(view.find("2 commits go to origin/trunk.").is_ok());
    assert!(view.find("1 changed file is not committed and stays here.").is_ok());
    drop(view);
    apply(&mut app, |ui| {
        ui.click("Cancel").expect("cancel button");
    });
    assert_eq!((app.push_question, tabs(&app)), (None, before), "nothing ran");
    let _ = app.update(Message::ConfirmPush);
    assert_eq!(tabs(&app), before, "nothing was asked");
    let _ = app.update(Message::GitPush);
    apply(&mut app, |ui| {
        ui.click("Push").expect("the button that agrees");
    });
    assert_eq!((app.push_question, tabs(&app)), (None, before + 1));
}

/// Runs git in `root` and gives its output.
fn git_in(root: &std::path::Path, arguments: &[&str]) -> String {
    let output = std::process::Command::new("git").args(arguments).current_dir(root).output().expect("git");
    assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Waits for a git action in a tab to show in the repository.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what} never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn push_sends_a_new_branch_to_origin_and_tracks_it() {
    let mut app = with_repository(Isolation::Full);
    let root = app.workspaces[0].record.directory.clone();
    let remote = root.with_extension("remote.git");
    git_in(&root, &["init", "-q", "--bare", &remote.display().to_string()]);
    git_in(&root, &["remote", "add", "origin", &remote.display().to_string()]);
    let before = app.active_tabs().expect("tabs").iter().count();
    let _ = app.update(Message::GitPush);
    let _ = app.update(Message::Enter { run: false });
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), before + 1);
    let head = git_in(&root, &["rev-parse", "HEAD"]);
    wait_until("the push", || {
        let pushed = std::process::Command::new("git").args(["rev-parse", "trunk"]).current_dir(&remote).output().expect("git");
        String::from_utf8_lossy(&pushed.stdout).trim() == head
    });
    wait_until("tracking", || {
        std::process::Command::new("git").args(["rev-parse", "@{u}"]).current_dir(&root).output().is_ok_and(|output| output.status.success())
    });
}

#[test]
fn a_branch_is_switched_to_in_a_tab() {
    let mut app = with_repository(Isolation::Full);
    let root = app.workspaces[0].record.directory.clone();
    git_in(&root, &["branch", "side"]);
    git_in(&root, &["remote", "add", "origin", &root.with_extension("absent.git").display().to_string()]);
    git_in(&root, &["update-ref", "refs/remotes/origin/feature", "HEAD"]);
    let _ = app.update(Message::OpenBranches);
    assert!(!app.keyboard_is_free());
    let branches = crate::git::parse_branches(&run_now(&app, crate::git::branches_arguments()).expect("branches"));
    let _ = app.update(Message::BranchesLoaded { workspace: 1, branches: Ok(branches.clone()) });
    let _ = ui(&app);
    let names: Vec<&str> = branches.iter().map(|branch| branch.name.as_str()).collect();
    assert_eq!(names, ["side", "trunk", "origin/feature"]);
    let _ = app.update(Message::SwitchBranch(branches[0].clone()));
    assert!(app.branch_dialog.is_none());
    wait_until("the switch", || git_in(&root, &["branch", "--show-current"]) == "side");
    let _ = app.update(Message::SwitchBranch(branches[2].clone()));
    // This one may be typed into the tab of the first.
    wait_until("the remote switch", || {
        answer_terminals(&mut app);
        git_in(&root, &["branch", "--show-current"]) == "feature"
    });
}

#[test]
fn a_branch_is_created_from_the_branch_window() {
    let mut app = with_repository(Isolation::Full);
    let root = app.workspaces[0].record.directory.clone();
    git_in(&root, &["branch", "side"]);
    let _ = app.update(Message::OpenBranches);
    let branches = crate::git::parse_branches(&run_now(&app, crate::git::branches_arguments()).expect("branches"));
    let _ = app.update(Message::BranchesLoaded { workspace: 1, branches: Ok(branches) });
    let _ = app.update(Message::NewBranchChanged("-bad".to_owned()));
    let _ = app.update(Message::CreateBranch);
    assert!(app.branch_dialog.as_ref().expect("still open").error.is_some());
    let _ = app.update(Message::NewBranchChanged("side".to_owned()));
    let _ = app.update(Message::CreateBranch);
    assert!(app.branch_dialog.as_ref().expect("still open").error.is_some(), "an existing branch is switched to, not made");
    let _ = app.update(Message::NewBranchChanged(" fresh/one ".to_owned()));
    let _ = ui(&app);
    let _ = app.update(Message::CreateBranch);
    assert!(app.branch_dialog.is_none());
    wait_until("the new branch", || git_in(&root, &["branch", "--show-current"]) == "fresh/one");
}

#[test]
fn pull_opens_a_tab_in_the_workspace() {
    let mut app = with_repository(Isolation::Full);
    let before = app.active_tabs().expect("tabs").iter().count();
    let _ = app.update(Message::GitPull);
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), before + 1);
}

/// Lets the terminals' programs hear from the window, as a shell that asks what the terminal
/// can do waits for the answer before it reads a command.
fn answer_terminals(app: &mut App) {
    for event in app.events.arrived() {
        app.handle_terminal_event(event);
    }
}

/// Waits until the shell in front stays at its prompt: one that still starts runs programs of
/// its own, between which it looks as if it waited.
fn wait_for_prompt(app: &mut App) {
    let shell = crate::sandbox::login_shell();
    let mut since = None;
    wait_until("the prompt", || {
        answer_terminals(app);
        let waits = app.active_tabs().expect("tabs").active().terminal.at_prompt(&shell);
        since = if waits { since.or_else(|| Some(Instant::now())) } else { None };
        since.is_some_and(|since| since.elapsed() > Duration::from_millis(500))
    });
}

/// Runs two git commands one after the other, and tells how many tabs they opened.
fn two_git_commands(isolation: Isolation) -> usize {
    let mut app = with_repository(isolation);
    let root = app.workspaces[0].record.directory.clone();
    git_in(&root, &["branch", "side"]);
    let before = app.active_tabs().map_or(0, |tabs| tabs.iter().count());
    // There is nothing to pull from, so this one only leaves its tab at a prompt.
    let _ = app.update(Message::GitPull);
    wait_for_prompt(&mut app);
    let first = app.active_tabs().expect("tabs").active().id;
    // Another tab in front does not keep the command from the one it ran in.
    app.open_terminal(Launch::default());
    let _ = app.update(Message::SwitchBranch(crate::git::Branch { name: "side".to_owned(), remote: false }));
    assert_eq!(app.active_tabs().expect("tabs").active().id, first, "the tab of the first command shows");
    wait_until("the switch", || {
        answer_terminals(&mut app);
        git_in(&root, &["branch", "--show-current"]) == "side"
    });
    app.active_tabs().expect("tabs").iter().count() - before - 1
}

#[test]
fn the_next_git_command_runs_in_the_tab_of_the_last() {
    assert_eq!(two_git_commands(Isolation::Full), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_sandbox_s_next_git_command_runs_in_the_tab_of_the_last() {
    if Isolation::available().contains(&Isolation::Offline) {
        assert_eq!(two_git_commands(Isolation::Offline), 1);
    }
}

#[test]
fn a_git_command_leaves_a_working_tab_alone() {
    let mut app = with_repository(Isolation::Full);
    let _ = app.update(Message::GitPull);
    let shell = crate::sandbox::login_shell();
    wait_for_prompt(&mut app);
    let tabs = app.active_tabs().expect("tabs").iter().count();
    // Every shell runs a program called by name; this one waits for the line that follows.
    app.active_tabs_mut().expect("tabs").active_mut().input(b"git hash-object --stdin\r".to_vec());
    wait_until("the program", || {
        answer_terminals(&mut app);
        !app.active_tabs().expect("tabs").active().terminal.at_prompt(&shell)
    });
    let _ = app.update(Message::GitPull);
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), tabs + 1);
}

/// Reads the changes the commit window lists, as its background task would.
fn load_commit_changes(app: &mut App) {
    let (prefix, status) = app.change_commands(0).expect("commands");
    let changes = crate::app::git_actions::read_changes(prefix, status);
    let _ = app.update(Message::CommitChangesLoaded { workspace: 1, changes });
}

#[test]
fn a_commit_needs_a_message_and_runs_in_a_tab() {
    let mut app = with_repository(Isolation::Full);
    let root = app.workspaces[0].record.directory.clone();
    std::fs::write(root.join("left out.txt"), "x").expect("file");
    let _ = app.update(Message::OpenCommitDialog);
    assert!(!app.keyboard_is_free());
    let _ = app.update(Message::CommitNameChanged("Tester".to_owned()));
    let _ = app.update(Message::CommitEmailChanged("tester@example.com".to_owned()));
    let _ = app.update(Message::SubmitCommit);
    assert!(app.commit_dialog.as_ref().is_some_and(|dialog| dialog.error.is_some()));
    let _ = app.update(Message::CommitMessageChanged("second".to_owned()));
    let _ = app.update(Message::SubmitCommit);
    assert!(app.commit_dialog.as_ref().is_some_and(|dialog| dialog.error.is_some()), "the files are not read yet");
    load_commit_changes(&mut app);
    let _ = app.update(Message::CommitToggleFile("left out.txt".to_owned()));
    let _ = ui(&app);
    let before = app.active_tabs().expect("tabs").iter().count();
    let _ = app.update(Message::SubmitCommit);
    assert!(app.commit_dialog.is_none());
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), before + 1);
    let started = Instant::now();
    loop {
        let log = std::process::Command::new("git").args(["log", "--format=%s %an"]).current_dir(&root).output().expect("git");
        if String::from_utf8_lossy(&log.stdout).contains("second Tester") {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "the commit never happened");
        std::thread::sleep(Duration::from_millis(50));
    }
    let committed = std::process::Command::new("git").args(["show", "--name-only", "--format="]).current_dir(&root).output().expect("git");
    let committed = String::from_utf8_lossy(&committed.stdout).into_owned();
    assert!(committed.contains("changed.txt"), "{committed}");
    assert!(!committed.contains("left out.txt"), "{committed}");
}

#[test]
fn a_file_left_out_takes_its_moved_source_along() {
    use crate::changes::{ChangeSet, parse_status};
    let mut app = with_repository(Isolation::Full);
    let _ = app.update(Message::OpenCommitDialog);
    let set = ChangeSet::new(parse_status(" M a\0R  new\0old\0?? b\0", ""));
    let _ = app.update(Message::CommitChangesLoaded { workspace: 1, changes: Ok(set) });
    let _ = app.update(Message::CommitToggleFile("new".to_owned()));
    let dialog = app.commit_dialog.as_mut().expect("dialog");
    assert_eq!(dialog.excluded_paths(), ["old", "new"]);
    dialog.toggle_all();
    assert!(dialog.excluded.is_empty(), "some were left out, so all come back");
    dialog.toggle_all();
    assert_eq!(dialog.excluded.len(), 3);
    let _ = app.update(Message::CommitNameChanged("T".to_owned()));
    let _ = app.update(Message::CommitEmailChanged("t@t".to_owned()));
    let _ = app.update(Message::CommitMessageChanged("m".to_owned()));
    let _ = app.update(Message::SubmitCommit);
    let error = app.commit_dialog.as_ref().and_then(|dialog| dialog.error.clone());
    assert!(error.is_some_and(|error| error.contains("at least one")));
}

#[test]
fn the_global_author_comes_before_the_last_one() {
    use crate::app::git_actions::author;
    let last = "Last".to_owned();
    assert_eq!(author(Some("Global".to_owned()), Some(&last)), "Global");
    assert_eq!(author(None, Some(&last)), "Last");
    assert_eq!(author(None, None), "");
}

#[cfg(target_os = "linux")]
#[test]
fn a_sandbox_can_get_its_own_key() {
    let mut app = with_repository(Isolation::Offline);
    let _ = app.update(Message::OpenKeysDialog);
    let _ = app.update(Message::GenerateKey);
    let dialog = app.keys_dialog.as_ref().expect("dialog");
    assert_eq!(dialog.keys.len(), 1, "{:?}", dialog.error);
    let _ = ui(&app);
    let home = app.store.private_home(1, Isolation::Offline);
    assert!(home.join(".ssh").join(&dialog.keys[0].name).exists());
}

#[test]
fn a_commit_without_an_author_is_refused_and_the_author_is_remembered() {
    let mut app = with_repository(Isolation::Full);
    let _ = app.update(Message::OpenCommitDialog);
    let _ = app.update(Message::CommitNameChanged(String::new()));
    let _ = app.update(Message::CommitMessageChanged("message".to_owned()));
    let _ = app.update(Message::SubmitCommit);
    assert!(app.commit_dialog.as_ref().and_then(|dialog| dialog.error.as_deref()).is_some_and(|error| error.contains("author")));
    let _ = app.update(Message::CommitNameChanged("Tester".to_owned()));
    let _ = app.update(Message::CommitEmailChanged("t@example.com".to_owned()));
    load_commit_changes(&mut app);
    let _ = app.update(Message::SubmitCommit);
    assert!(app.commit_dialog.is_none());
    run(&mut app, Message::OpenCommitDialog);
    let expected = crate::git::global_setting("user.name").unwrap_or_else(|| "Tester".to_owned());
    assert_eq!(app.commit_dialog.as_ref().expect("dialog").name, expected);
}


#[test]
fn a_printed_path_opens_in_the_panel_at_its_line() {
    use crate::terminal::paths::PrintedPath;
    let mut app = with_project();
    let printed = PrintedPath { path: "note.md".to_owned(), line: Some(3) };
    let _ = app.update(Message::View(Action::OpenPath(printed)));
    assert!(app.files_open);
    let panel = app.workspaces[0].files.as_ref().expect("panel");
    assert!(panel.tree.selected().is_some_and(|path| path.ends_with("note.md")));
    assert_eq!(panel.viewer.jump.map(|(_, line)| line), Some(2), "lines count from 1 in tools, from 0 here");
    assert!(app.notice.is_none());

    let outside = PrintedPath { path: "../../etc/hosts".to_owned(), line: None };
    let _ = app.update(Message::View(Action::OpenPath(outside)));
    assert!(app.notice.as_deref().is_some_and(|notice| notice.contains("not a file in this workspace")));
}

#[cfg(unix)]
#[test]
fn a_program_in_the_project_does_not_start_from_the_panel() {
    use std::os::unix::fs::PermissionsExt;
    let mut app = with_project();
    let program = app.workspaces[0].record.directory.join("run-me");
    std::fs::write(&program, "#!/bin/sh\ntouch started\n").expect("program");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let _ = app.update(Message::ToggleFiles);
    assert!(app.workspaces[0].files.as_mut().expect("panel").tree.reveal(&program));
    let _ = app.update(Message::OpenExternally);
    assert!(app.notice.as_deref().is_some_and(|notice| notice.contains("not started")), "{:?}", app.notice);
    assert!(!app.workspaces[0].record.directory.join("started").exists());
}

fn commit_file(root: &std::path::Path, name: &str, text: &str) {
    std::fs::write(root.join(name), text).expect("file");
    for arguments in [vec!["add", name], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "add"]] {
        let status = std::process::Command::new("git").args(&arguments).current_dir(root).output().expect("git");
        assert!(status.status.success(), "{arguments:?}");
    }
}

#[test]
fn uncommitted_changes_show_with_their_diffs() {
    let app = with_repository(Isolation::Full);
    let root = app.workspaces[0].record.directory.clone();
    commit_file(&root, "tracked.txt", "one\n");
    std::fs::write(root.join("tracked.txt"), "two\n").expect("file");
    let prefix = run_now(&app, crate::git::prefix_arguments()).expect("prefix");
    let changes = crate::changes::parse_status(&run_now(&app, crate::git::changes_arguments()).expect("status"), prefix.trim());
    let tracked = changes.iter().find(|change| change.path == "tracked.txt").expect("tracked change");
    assert!(!tracked.untracked());
    let fresh = changes.iter().find(|change| change.path == "changed.txt").expect("new file");
    assert!(fresh.untracked());

    let diff = run_now(&app, crate::git::diff_arguments(&["tracked.txt"], "HEAD")).expect("diff");
    assert!(diff.contains("-one") && diff.contains("+two"), "{diff}");
    let added = crate::git::run_diff(app.git_command(0, crate::git::new_file_arguments("changed.txt")).expect("command")).expect("new file diff");
    assert!(added.contains("+x"), "{added}");
}

#[test]
fn a_folder_inside_a_repository_names_paths_from_itself() {
    let app = with_repository(Isolation::Full);
    let root = app.workspaces[0].record.directory.clone();
    std::fs::create_dir_all(root.join("inner")).expect("folder");
    std::fs::write(root.join("inner/new.txt"), "x").expect("file");
    let mut inner = with_workspaces(&["inner"]);
    inner.workspaces[0].record.directory = root.join("inner");
    let prefix = run_now(&inner, crate::git::prefix_arguments()).expect("prefix");
    assert_eq!(prefix.trim(), "inner/");
    let changes = crate::changes::parse_status(&run_now(&inner, crate::git::changes_arguments()).expect("status"), prefix.trim());
    let paths: Vec<&str> = changes.iter().map(|change| change.path.as_str()).collect();
    assert_eq!(paths, ["new.txt"], "only the folder's own changes");
}

#[test]
fn a_repository_without_commits_compares_with_the_empty_tree() {
    let app = with_project();
    let root = app.workspaces[0].record.directory.clone();
    let status = std::process::Command::new("git").args(["init", "-q"]).current_dir(&root).status();
    assert!(status.expect("git").success());
    std::fs::write(root.join("staged.txt"), "x\n").expect("file");
    let status = std::process::Command::new("git").args(["add", "staged.txt"]).current_dir(&root).status();
    assert!(status.expect("git").success());
    assert!(run_now(&app, crate::git::diff_arguments(&["."], "HEAD")).is_err());
    let diff = run_now(&app, crate::git::diff_arguments(&["."], crate::git::EMPTY_TREE)).expect("diff");
    assert!(diff.contains("+x"), "{diff}");
}

#[test]
fn a_diff_never_runs_the_repository_s_diff_program() {
    let app = with_repository(Isolation::Full);
    let root = app.workspaces[0].record.directory.clone();
    commit_file(&root, "tracked.txt", "one\n");
    std::fs::write(root.join("tracked.txt"), "two\n").expect("file");
    let outside = root.with_extension("diffed");
    let program = format!("touch '{}' #", outside.display());
    for key in ["diff.external", "diff.default.textconv"] {
        let status = std::process::Command::new("git").args(["config", key, &program]).current_dir(&root).status();
        assert!(status.expect("git").success());
    }
    let _ = run_now(&app, crate::git::diff_arguments(&["."], "HEAD"));
    let _ = crate::git::run_diff(app.git_command(0, crate::git::new_file_arguments("changed.txt")).expect("command"));
    assert!(!outside.exists());
}

#[test]
fn choosing_a_change_asks_for_its_diff_and_drops_an_older_one() {
    use crate::changes::{ChangeSet, parse_status};
    let mut app = with_repository(Isolation::Full);
    let _ = app.update(Message::ToggleFiles);
    let set = ChangeSet::new(parse_status(" M a.txt\0?? b.txt\0", ""));
    let _ = app.update(Message::ChangesLoaded { workspace: 1, changes: Ok(set.clone()) });
    fn panel(app: &App) -> &super::super::file_panel::ChangesPanel {
        &app.workspaces[0].files.as_ref().expect("panel").changes
    }
    assert_eq!(panel(&app).list.len(), 3);
    let before = panel(&app).request;
    let _ = app.update(Message::ChangeClicked(2));
    assert_eq!(panel(&app).selected.as_deref(), Some("b.txt"));
    assert_eq!(panel(&app).request, before + 1);

    let lines = crate::changes::diff_lines("+x\n");
    let _ = app.update(Message::DiffLoaded { workspace: 1, request: before, diff: Ok(lines.clone()) });
    assert!(panel(&app).diff.is_none(), "an older diff is dropped");
    let _ = app.update(Message::DiffLoaded { workspace: 1, request: before + 1, diff: Ok(lines) });
    assert!(panel(&app).diff.is_some());

    // Once b.txt is committed, the view falls back to all changes.
    let set = ChangeSet::new(parse_status(" M a.txt\0", ""));
    let _ = app.update(Message::ChangesLoaded { workspace: 1, changes: Ok(set) });
    assert_eq!(panel(&app).selected, None);
}

#[cfg(target_os = "linux")]
#[test]
fn docker_reaches_a_sandbox_through_its_proxy_and_stops_with_it() {
    use super::super::access::AccessMessage;
    let mut app = with_project();
    app.workspaces[0].record.isolation = Isolation::Sandbox;
    let _ = app.update(Message::ToggleLevelMenu(1, Place::TopBar));
    apply(&mut app, |ui| {
        ui.click("Access…").expect("the access item under the levels");
    });
    assert!(app.access_dialog.is_some());
    apply(&mut app, |ui| {
        ui.click("On").expect("docker on");
    });
    assert!(app.workspaces[0].record.access.docker);
    assert!(app.store.load().workspaces[0].access.docker, "saved");

    // A sandbox with network starts through this program as its launcher, which a test is not,
    // so what it would run is read instead.
    let record = app.workspaces[0].record.clone();
    let launch = app.isolate(&record, Launch::default(), None, true).expect("isolated");
    let arguments = &launch.env.iter().find(|(name, _)| name == crate::sandbox::ARGUMENTS_VARIABLE).expect("arguments").1;
    assert!(arguments.contains("unix:///run/rustyshell-docker/docker.sock"), "{arguments}");
    assert!(app.hub.folder().join("docker-1").join(crate::docker::SOCKET).exists());
    assert!(app.docker.is_running(1));

    // A folder that turned into one the sandbox may not have stops the proxy with it.
    let folder = crate::test_folder::test_folder("writable");
    app.workspaces[0].record.access.writable.push(std::fs::canonicalize(&folder).expect("resolved"));
    app.refresh_docker(1);
    assert!(app.docker.is_running(1));
    let _ = std::fs::remove_dir(&folder);
    app.refresh_docker(1);
    assert!(!app.docker.is_running(1), "not started for a folder that fails its checks");
    app.workspaces[0].record.access.writable.clear();
    assert!(app.docker_folder(&app.workspaces[0].record.clone()).is_ok());

    let _ = app.update(Message::Access(AccessMessage::Open(1)));
    let _ = app.update(Message::Access(AccessMessage::Docker(false)));
    assert!(!app.docker.is_running(1), "turning it off cuts running sandboxes off at once");
    assert!(!app.hub.folder().join("docker-1").join(crate::docker::SOCKET).exists());
}

#[cfg(target_os = "linux")]
#[test]
fn an_offline_workspace_gets_no_docker() {
    let mut app = with_project();
    app.workspaces[0].record.isolation = Isolation::Offline;
    app.workspaces[0].record.access.docker = true;
    let script = "test -e /var/run/docker.sock && echo has-docker || echo no-docker; sleep 5";
    let program = (crate::git::script_shell(), vec!["-c".to_owned(), script.to_owned()]);
    app.open_terminal(Launch { program: Some(program), directory: None, env: Vec::new() });
    wait_for(&app, "no-docker");
    assert!(!app.docker.is_running(1));
}

#[cfg(target_os = "linux")]
#[test]
fn the_docker_proxy_ends_with_the_last_terminal() {
    let mut app = with_project();
    let id = app.workspaces[0].tabs.as_ref().expect("a terminal").active().id;
    // The terminal runs at full access; the level changes underneath it, as a test cannot start
    // a sandbox with network.
    app.workspaces[0].record.isolation = Isolation::Sandbox;
    app.workspaces[0].record.access.docker = true;
    let record = app.workspaces[0].record.clone();
    assert!(app.git_command(0, vec!["status".to_owned()]).is_some());
    assert!(!app.docker.is_running(1), "a git command read in the background needs no Docker");
    app.docker_folder(&record).expect("started");
    assert!(app.docker.is_running(1));

    app.close_tab(id);
    assert!(app.workspaces[0].tabs.is_none());
    assert!(!app.docker.is_running(1), "no terminal is left to use it");
    assert!(!app.hub.folder().join("docker-1").join(crate::docker::SOCKET).exists());
}

#[cfg(target_os = "linux")]
#[test]
fn access_changed_under_running_terminals_offers_their_restart() {
    let mut app = with_project();
    let _ = app.update(Message::ToggleLevelMenu(1, Place::TopBar));
    apply_and_run(&mut app, |ui| {
        ui.click("Offline").expect("menu item");
    });
    run(&mut app, Message::ConfirmLevel);
    let first = app.active_terminal().expect("terminal").id();
    let _ = app.update(Message::Access(crate::app::access::AccessMessage::Open(1)));
    assert!(ui(&app).find("Restart terminals").is_err(), "nothing changed yet");
    let _ = app.update(Message::Access(crate::app::access::AccessMessage::Docker(true)));
    assert!(ui(&app).find("The terminals running now still have the access they started with.").is_ok());

    apply_and_run(&mut app, |ui| {
        ui.click("Restart terminals").expect("restart");
    });
    assert!(app.access_dialog.is_none());
    assert_eq!(app.workspaces[0].record.isolation, Isolation::Offline, "the level stays");
    assert_ne!(app.active_terminal().expect("a terminal again").id(), first, "{:?}", app.notice);
}

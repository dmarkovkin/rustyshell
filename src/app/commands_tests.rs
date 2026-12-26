//! The search window and the library of commands in it.

use super::*;
use crate::app::commands::CommandMessage;
use crate::app::icons::tool_id;
use crate::app::top_bar::SEARCH;

fn send(app: &mut App, message: CommandMessage) {
    let _ = app.update(Message::Commands(message));
}

fn add(app: &mut App, alias: &str, command: &str) {
    send(app, CommandMessage::New);
    send(app, CommandMessage::Alias(alias.to_owned()));
    send(app, CommandMessage::Command(command.to_owned()));
    send(app, CommandMessage::Save);
}

fn editor(app: &App) -> &crate::app::commands::Editor {
    app.palette.as_ref().and_then(|palette| palette.editor.as_ref()).expect("a command being written")
}

fn titles(app: &App) -> Vec<String> {
    app.found().into_iter().map(|found| found.title).collect()
}

fn count(app: &App, needle: &str) -> usize {
    screen(app).matches(needle).count()
}

/// Waits until `needle` shows `times` times, as the terminal works on its own thread.
fn wait_count(app: &App, needle: &str, times: usize) {
    let started = Instant::now();
    while count(app, needle) < times {
        assert!(started.elapsed() < Duration::from_secs(10), "{needle:?} shown {} times", count(app, needle));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_cmds_button_opens_the_library() {
    let mut app = app("cat");
    apply(&mut app, |ui| {
        ui.click(tool_id(SEARCH)).expect("commands button");
    });
    assert!(app.palette.is_some());
    assert!(!app.keyboard_is_free(), "the search field owns the keyboard");
}

#[test]
fn ctrl_shift_p_opens_the_library() {
    let mut app = app("cat");
    apply(&mut app, |ui| {
        ui.simulate([key("P", Code::KeyP, Modifiers::CTRL | Modifiers::SHIFT)]);
    });
    assert!(app.palette.is_some());
}

#[test]
fn commands_are_saved_and_an_alias_is_replaced() {
    let mut app = app("cat");
    send(&mut app, CommandMessage::Open);
    add(&mut app, "gs", "git status");
    add(&mut app, "gs", "git status -sb");
    add(&mut app, "bad alias", "ls");
    assert!(editor(&app).error.is_some());
    let saved = app.store.load().commands;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].command, "git status -sb");
}

#[test]
fn enter_pastes_the_best_match_without_running_it() {
    let mut app = app("cat");
    send(&mut app, CommandMessage::Open);
    add(&mut app, "greet", "echo first-command");
    add(&mut app, "g", "echo second-command");
    send(&mut app, CommandMessage::Query("g".to_owned()));
    send(&mut app, CommandMessage::Submit { run: false });
    assert!(app.palette.is_none(), "pasting hands the keyboard back");
    wait_count(&app, "second-command", 1);
    std::thread::sleep(Duration::from_millis(100));
    // cat repeats a line only once Enter arrives.
    assert_eq!(count(&app, "second-command"), 1);
    assert_eq!(count(&app, "first-command"), 0);
}

#[test]
fn arrows_choose_and_run_presses_enter() {
    let mut app = app("cat");
    send(&mut app, CommandMessage::Open);
    add(&mut app, "one", "echo first-command");
    add(&mut app, "two", "echo second-command");
    send(&mut app, CommandMessage::Step(1));
    send(&mut app, CommandMessage::Step(100));
    let last = app.found().len() - 1;
    assert_eq!(app.palette.as_ref().map(|palette| palette.selected), Some(last), "the end of the list");
    send(&mut app, CommandMessage::Step(-100));
    send(&mut app, CommandMessage::Step(1));
    assert_eq!(app.palette.as_ref().map(|palette| palette.selected), Some(1));
    send(&mut app, CommandMessage::Submit { run: true });
    wait_count(&app, "second-command", 2);
}

#[test]
fn removing_a_command_asks_first() {
    let mut app = app("cat");
    send(&mut app, CommandMessage::Open);
    add(&mut app, "gs", "git status");
    send(&mut app, CommandMessage::Remove("gs".to_owned()));
    assert_eq!(app.commands.len(), 1);
    assert!(ui(&app).find("remove?").is_ok());
    send(&mut app, CommandMessage::Remove("gs".to_owned()));
    assert!(app.commands.is_empty());
    assert!(app.store.load().commands.is_empty());
}

#[test]
fn edit_fills_the_form() {
    let mut app = app("cat");
    send(&mut app, CommandMessage::Open);
    add(&mut app, "gs", "git status");
    send(&mut app, CommandMessage::Edit(0));
    assert_eq!((editor(&app).alias.as_str(), editor(&app).command.as_str()), ("gs", "git status"));
    send(&mut app, CommandMessage::Alias("st".to_owned()));
    let _ = app.update(Message::Enter { run: false });
    assert_eq!(app.store.load().commands.iter().map(|item| item.alias.clone()).collect::<Vec<_>>(), ["st"], "renamed, not added");
    assert!(app.palette.is_some(), "back to the list");
}

#[test]
fn escape_leaves_the_form_before_the_window() {
    let mut app = app("cat");
    send(&mut app, CommandMessage::Open);
    send(&mut app, CommandMessage::New);
    let _ = app.update(Message::Escape);
    assert!(app.palette.as_ref().is_some_and(|palette| palette.editor.is_none()));
    let _ = app.update(Message::Escape);
    assert!(app.palette.is_none());
}

#[test]
fn a_terminal_is_found_by_its_name_and_shown() {
    let mut app = app("cat");
    let first = app.active_tabs().expect("tabs").active().id;
    app.active_tabs_mut().expect("tabs").active_mut().name = Some("server".to_owned());
    let _ = app.update(Message::NewTab);
    send(&mut app, CommandMessage::Open);
    send(&mut app, CommandMessage::Query("SERV".to_owned()));
    assert_eq!(titles(&app), ["server"]);
    let _ = app.update(Message::Enter { run: false });
    assert_eq!(app.active_tabs().expect("tabs").active().id, first);
    assert!(app.palette.is_none());
}

#[test]
fn the_shown_terminal_is_not_offered_and_a_stopped_workspace_is() {
    let mut app = app("cat");
    let mut other = app.workspaces[0].record.clone();
    (other.id, other.name) = (2, "quiet".to_owned());
    app.workspaces.push(crate::app::Workspace { record: other, tabs: None, files: None, error: None, git: None, git_tab: None, remote: None });
    app.active_tabs_mut().expect("tabs").active_mut().name = Some("quiet too".to_owned());
    send(&mut app, CommandMessage::Open);
    send(&mut app, CommandMessage::Query("quiet".to_owned()));
    assert_eq!(titles(&app), ["quiet"]);
    let _ = app.update(Message::Enter { run: false });
    assert_eq!(app.active, Some(1));
    assert!(app.workspaces[1].tabs.is_some(), "it opens a terminal");
}

#[test]
fn actions_run_from_the_list() {
    let mut app = app("cat");
    send(&mut app, CommandMessage::Open);
    send(&mut app, CommandMessage::Query("larger".to_owned()));
    let _ = app.update(Message::Enter { run: false });
    assert_eq!(app.font_size, FONT_SIZE + 1.0);
    send(&mut app, CommandMessage::Open);
    apply(&mut app, |ui| {
        ui.click("New terminal").expect("the action");
    });
    assert_eq!(app.active_tabs().expect("tabs").iter().count(), 2);
    send(&mut app, CommandMessage::Open);
    send(&mut app, CommandMessage::Query("settings".to_owned()));
    let _ = app.update(Message::Enter { run: false });
    assert!(app.settings.is_some() && app.palette.is_none());
}

#[test]
fn git_is_offered_only_in_a_repository() {
    let mut app = app("cat");
    send(&mut app, CommandMessage::Open);
    assert!(!titles(&app).contains(&"Push".to_owned()));
    app.workspaces[0].git = crate::git::parse_status("# branch.head main\n");
    assert!(titles(&app).contains(&"Push".to_owned()));
}

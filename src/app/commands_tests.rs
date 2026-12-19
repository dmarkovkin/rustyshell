//! The command library window.

use super::*;
use crate::app::commands::CommandMessage;
use crate::app::icons::tool_id;
use crate::app::tab_bar::COMMANDS;

fn send(app: &mut App, message: CommandMessage) {
    let _ = app.update(Message::Commands(message));
}

fn add(app: &mut App, alias: &str, command: &str) {
    send(app, CommandMessage::Alias(alias.to_owned()));
    send(app, CommandMessage::Command(command.to_owned()));
    send(app, CommandMessage::Save);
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
        ui.click(tool_id(COMMANDS)).expect("commands button");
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
    assert!(app.palette.as_ref().and_then(|palette| palette.error.as_ref()).is_some());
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
    send(&mut app, CommandMessage::Submit);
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
    send(&mut app, CommandMessage::Step(5));
    send(&mut app, CommandMessage::Step(-1));
    send(&mut app, CommandMessage::Step(1));
    assert_eq!(app.palette.as_ref().map(|palette| palette.selected), Some(1));
    send(&mut app, CommandMessage::Paste { index: 1, run: true });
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
    let palette = app.palette.as_ref().expect("palette");
    assert_eq!((palette.alias.as_str(), palette.command.as_str()), ("gs", "git status"));
}

//! Renaming workspaces and tabs.

use super::*;
use crate::app::rename::{RenameMessage, RenameTarget};

fn rename(app: &mut App, message: RenameMessage) {
    let _ = app.update(Message::Rename(message));
}

#[test]
fn a_double_click_renames_a_workspace_and_the_name_is_kept() {
    let mut app = super::workspaces::with_workspaces(&["one", "two"]);
    apply(&mut app, |ui| {
        ui.click("two").expect("first click");
        ui.click("two").expect("second click");
    });
    assert!(app.renaming.as_ref().is_some_and(|renaming| renaming.target == RenameTarget::Workspace(2)));
    assert!(!app.keyboard_is_free(), "the field owns the keyboard");
    rename(&mut app, RenameMessage::Text("  backend  ".to_owned()));
    rename(&mut app, RenameMessage::Submit);
    assert!(app.renaming.is_none());
    assert_eq!(app.workspaces[1].record.name, "backend");
    assert_eq!(app.store.load().workspaces[1].name, "backend");
}

#[test]
fn an_empty_name_leaves_a_workspace_as_it_was() {
    let mut app = super::workspaces::with_workspaces(&["one"]);
    rename(&mut app, RenameMessage::Start(RenameTarget::Workspace(1)));
    rename(&mut app, RenameMessage::Text("   ".to_owned()));
    rename(&mut app, RenameMessage::Submit);
    assert_eq!(app.workspaces[0].record.name, "one");
}

#[test]
fn escape_cancels_renaming() {
    let mut app = super::workspaces::with_workspaces(&["one"]);
    rename(&mut app, RenameMessage::Start(RenameTarget::Workspace(1)));
    rename(&mut app, RenameMessage::Text("other".to_owned()));
    let _ = app.update(Message::Escape);
    assert!(app.renaming.is_none());
    assert_eq!(app.workspaces[0].record.name, "one");
}

#[test]
fn a_named_tab_keeps_its_name_until_it_is_cleared() {
    let mut app = app("cat");
    let id = app.active_tabs().expect("tabs").active().id;
    rename(&mut app, RenameMessage::Start(RenameTarget::Tab(id)));
    rename(&mut app, RenameMessage::Text("server".to_owned()));
    rename(&mut app, RenameMessage::Submit);
    let title = |app: &App| app.active_tabs().expect("tabs").active().label().to_owned();
    assert_eq!(title(&app), "server");
    let event = alacritty_terminal::event::Event::Title("vim".to_owned());
    let _ = app.update(Message::Terminal(TerminalEvent::Emulator { id, event }));
    assert_eq!(title(&app), "server", "the program cannot rename it");
    rename(&mut app, RenameMessage::Start(RenameTarget::Tab(id)));
    rename(&mut app, RenameMessage::Text(String::new()));
    rename(&mut app, RenameMessage::Submit);
    assert_eq!(title(&app), "vim", "an empty name gives the program's title back");
    assert_eq!(app.title(), "rustyshell", "the window keeps its own name");
}

#[test]
fn a_terminal_is_called_by_what_goes_on_there() {
    let mut app = app("cat");
    let id = app.active_tabs().expect("tabs").active().id;
    let title = |app: &mut App, title: &str| {
        let event = alacritty_terminal::event::Event::Title(title.to_owned());
        let _ = app.update(Message::Terminal(TerminalEvent::Emulator { id, event }));
    };
    let command = |app: &mut App, command: Option<&str>| {
        let _ = app.update(Message::Terminal(TerminalEvent::Command { id, command: command.map(str::to_owned) }));
    };
    let label = |app: &App| app.active_tabs().expect("tabs").active().label().to_owned();
    title(&mut app, r"C:\WINDOWS\SYSTEM32\cmd.exe");
    assert_eq!(label(&app), "cmd");
    command(&mut app, Some("npm run dev"));
    assert_eq!(label(&app), "npm run dev");
    assert!(ui(&app).find("npm run dev").is_ok());
    title(&mut app, "Claude Code");
    assert_eq!(label(&app), "Claude Code", "a program that names itself knows best");
    title(&mut app, "~/project");
    assert_eq!(label(&app), "npm run dev", "a folder says less than a command");
    app.active_tabs_mut().expect("tabs").active_mut().commands.began(Duration::from_secs(60));
    command(&mut app, None);
    assert_eq!(label(&app), "~/project", "and more than one that has ended");
    title(&mut app, r"Administrator: C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe");
    let tab = app.active_tabs().expect("tabs").active();
    assert_eq!((tab.label(), tab.is_past()), ("npm run dev", true));
    assert_eq!(tab.link_label(), "PowerShell", "linked terminals are not told commands");
    title(&mut app, "");
    let tab = app.active_tabs().expect("tabs").active();
    assert_eq!(tab.title, tab.shell, "an empty title leaves the shell's name");
    app.active_tabs_mut().expect("tabs").active_mut().name = Some("server".to_owned());
    assert_eq!(label(&app), "server");
    assert!(!app.active_tabs().expect("tabs").active().is_past());
}

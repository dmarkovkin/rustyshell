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

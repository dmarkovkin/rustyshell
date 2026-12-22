//! Groups of workspaces, their tiles and the menus of the sidebar.

use super::*;
use super::workspaces::with_workspaces;
use crate::app::groups::{GroupMessage, ItemMenu, is_old};
use crate::app::item_menu::{LEVEL, MOVE, NEW, NO_GROUP, REMOVE_GROUP, RENAME};
use crate::app::rename::{RenameMessage, RenameTarget};
use crate::app::sidebar::UNGROUPED;
use crate::app::slots::{List, SlotMessage, layout};
use crate::app::tile_view::Tile;
use crate::tile::Hue;

const WEEK: i64 = 7 * 24 * 60 * 60;

fn group(app: &mut App, message: GroupMessage) {
    let _ = app.update(Message::Groups(message));
}

fn names(app: &App, list: List) -> Vec<Option<&str>> {
    layout(&app.workspaces, list).into_iter().map(|index| index.map(|index| app.workspaces[index].record.name.as_str())).collect()
}

fn right_click(app: &mut App, name: &str) {
    apply(app, |ui| {
        let at = ui.find(name).expect(name).bounds().center();
        ui.point_at(at);
        ui.simulate([moved(at), press(Button::Right), release(Button::Right)]);
    });
}

fn click(app: &mut App, name: &str) {
    apply(app, |ui| {
        ui.click(name).expect(name);
    });
}

/// "two" and "three" of three workspaces in a group called "Work".
fn with_group() -> App {
    let mut app = with_workspaces(&["one", "two", "three"]);
    group(&mut app, GroupMessage::New { workspace: 2 });
    let _ = app.update(Message::Rename(RenameMessage::Text("Work".to_owned())));
    let _ = app.update(Message::Rename(RenameMessage::Submit));
    group(&mut app, GroupMessage::MoveTo { workspace: 3, group: Some(1) });
    app
}

#[test]
fn a_right_click_moves_a_workspace_to_a_new_group_which_is_named_at_once() {
    let mut app = with_workspaces(&["one", "two", "three"]);
    right_click(&mut app, "two");
    assert_eq!(app.item_menu, Some(ItemMenu::Workspace(2)));
    assert!(!app.keyboard_is_free(), "the menu has a field");
    assert!(app.workspaces[1].tabs.is_none(), "nothing starts");
    click(&mut app, MOVE);
    click(&mut app, NEW);
    assert!(app.item_menu.is_none());
    assert!(app.renaming.as_ref().is_some_and(|renaming| renaming.target == RenameTarget::Group(1)));
    let _ = app.update(Message::Rename(RenameMessage::Text(" Work ".to_owned())));
    let _ = app.update(Message::Rename(RenameMessage::Submit));
    assert_eq!((names(&app, List::Folders), names(&app, List::Group(1))), (vec![Some("one"), Some("three")], vec![Some("two")]));
    let saved = app.store.load();
    assert_eq!((saved.groups[0].name.as_str(), saved.workspaces[0].group), ("Work", Some(1)));

    right_click(&mut app, "two");
    click(&mut app, MOVE);
    click(&mut app, NO_GROUP);
    assert_eq!(names(&app, List::Folders), [Some("one"), Some("three"), Some("two")]);
    assert!(ui(&app).find("Work").is_ok(), "an empty group stays until it is removed");
}

#[test]
fn groups_stand_above_the_other_workspaces() {
    let app = with_group();
    assert_eq!(app.workspaces.iter().map(|item| item.record.id).collect::<Vec<_>>(), [2, 3, 1]);
    let mut view = ui(&app);
    let mut top = |name: &str| view.find(name).expect(name).bounds().y;
    let places = ["Work", "two", "three", UNGROUPED, "one", "SSH"].map(&mut top);
    assert!(places.is_sorted(), "{places:?}");
    drop(view);
    assert!(ui(&with_workspaces(&["one"])).find(UNGROUPED).is_err(), "without groups there is nothing to tell apart");
}

#[test]
fn a_click_folds_a_group_and_a_double_click_renames_it() {
    let mut app = with_group();
    click(&mut app, "Work");
    assert!(app.groups[0].collapsed && app.store.load().groups[0].collapsed);
    assert!(ui(&app).find("two").is_err());
    click(&mut app, "Work");
    assert!(ui(&app).find("two").is_ok());
    apply(&mut app, |ui| {
        ui.click("Work").expect("first click");
        ui.click("Work").expect("second click");
    });
    assert!(app.renaming.as_ref().is_some_and(|renaming| renaming.target == RenameTarget::Group(1)));
    assert!(!app.groups[0].collapsed, "it is as it was before");
    let _ = app.update(Message::Rename(RenameMessage::Text(String::new())));
    let _ = app.update(Message::Rename(RenameMessage::Submit));
    assert_eq!(app.groups[0].name, "Work");
}

#[test]
fn a_dragged_workspace_goes_to_another_group_and_out_of_it() {
    let mut app = with_group();
    let slot = |app: &mut App, message| {
        let _ = app.update(Message::Slots(message));
    };
    slot(&mut app, SlotMessage::Shift(true));
    let place = |app: &App, name: &str| ui(app).find(name).expect(name).bounds().center();
    let drag = |app: &mut App, from: &str, to: &str| {
        let (from, before) = (place(app, from), place(app, to));
        apply(app, |ui| {
            ui.point_at(from);
            ui.simulate([moved(from), press(Button::Left)]);
        });
        let after = place(app, to);
        apply(app, |ui| {
            ui.point_at(after);
            ui.simulate([moved(after)]);
        });
        slot(app, SlotMessage::Drop);
        (before, after)
    };
    drag(&mut app, "one", "two");
    assert_eq!((names(&app, List::Folders), names(&app, List::Group(1))), (vec![], vec![Some("one"), Some("two"), Some("three")]));
    assert_eq!(app.active_workspace().map(|item| item.record.id), Some(1));
    // Nothing outside a group is left to drop on, so the title takes it. Nothing above moves.
    let (before, after) = drag(&mut app, "two", "Workspaces");
    assert_eq!(before, after);
    assert_eq!((names(&app, List::Folders), names(&app, List::Group(1))), (vec![Some("two")], vec![Some("one"), Some("three")]));
    // The list below the groups has a title of its own, which takes the next one.
    drag(&mut app, "three", UNGROUPED);
    assert_eq!(names(&app, List::Folders), [Some("two"), Some("three")]);
    drag(&mut app, "three", "Work");
    // A folded group takes it by its line.
    group(&mut app, GroupMessage::Fold(1));
    drag(&mut app, "two", "Work");
    assert_eq!(names(&app, List::Group(1)), [Some("one"), Some("three"), Some("two")]);
}

#[test]
fn a_terminal_that_waits_in_a_folded_group_is_pointed_out_and_opens() {
    let mut app = with_group();
    let _ = app.update(Message::SelectWorkspace(2));
    let _ = app.update(Message::SelectWorkspace(1));
    let tabs = app.workspaces.iter_mut().find(|item| item.record.id == 2).and_then(|item| item.tabs.as_mut()).expect("tabs");
    tabs.active_mut().asked = u64::MAX;
    group(&mut app, GroupMessage::Fold(1));
    assert!(ui(&app).find("Waiting for your answer").is_ok(), "the notice on top shows it, too");
    // Its terminal opens from there, and the group stays folded.
    click(&mut app, "Waiting for your answer");
    assert_eq!(app.active_workspace().map(|item| item.record.id), Some(2));
    assert!(app.groups[0].collapsed);
}

#[test]
fn a_removed_group_leaves_its_workspaces_in_the_list() {
    let mut app = with_group();
    group(&mut app, GroupMessage::New { workspace: 1 });
    let _ = app.update(Message::Escape);
    right_click(&mut app, "Work");
    assert_eq!(app.item_menu, Some(ItemMenu::Group(1)));
    click(&mut app, "Move down");
    assert_eq!(app.groups.iter().map(|group| group.id).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(app.workspaces.iter().map(|item| item.record.id).collect::<Vec<_>>(), [1, 2, 3], "the workspaces follow their groups");
    right_click(&mut app, "Work");
    click(&mut app, REMOVE_GROUP);
    assert_eq!(names(&app, List::Folders), [Some("two"), Some("three")]);
    assert_eq!((app.groups.len(), app.store.load().groups.len()), (1, 1));
    assert_eq!(app.active_workspace().map(|item| item.record.id), Some(1));
}

#[test]
fn a_tile_keeps_its_color_and_its_letters_can_change() {
    let mut app = with_workspaces(&["billing-api", "infra"]);
    assert_eq!([Hue::Blue, Hue::Brown].map(Some), [app.workspaces[0].record.hue, app.workspaces[1].record.hue]);
    assert_eq!(app.store.load().workspaces[1].hue, Some(Hue::Brown));
    let mut ui = ui(&app);
    assert!(ui.find("BA").is_ok() && ui.find("IN").is_ok());
    drop(ui);
    group(&mut app, GroupMessage::SetHue { workspace: 2, hue: Hue::Pink });
    group(&mut app, GroupMessage::LettersChanged { workspace: 2, text: "k8s".to_owned() });
    let saved = app.store.load().workspaces[1].clone();
    assert_eq!((saved.hue, saved.letters.as_deref()), (Some(Hue::Pink), Some("K8")));
    group(&mut app, GroupMessage::LettersChanged { workspace: 2, text: String::new() });
    assert_eq!(Tile::of(&app.workspaces[1].record), Tile::of(&WorkspaceRecord { hue: Some(Hue::Pink), name: "infra".to_owned(), ..Default::default() }));
}

#[test]
fn a_workspace_left_alone_for_a_week_steps_back_until_it_is_opened() {
    let mut app = with_workspaces(&["one", "two", "three"]);
    let now = crate::usage::now();
    assert!(app.workspaces.iter().all(|item| !is_old(&item.record, now)), "after an update everything counts as just opened");
    let height = |app: &App| {
        let mut ui = ui(app);
        ui.find("three").expect("three").bounds().center().y - ui.find("one").expect("one").bounds().center().y
    };
    let usual = height(&app);
    app.workspaces[1].record.opened = Some(now - WEEK - 60);
    assert!(is_old(&app.workspaces[1].record, now));
    assert!(height(&app) < usual, "its line is lower");
    // It is found and opened as any other, and a double click renames it.
    apply(&mut app, |ui| {
        ui.click("two").expect("first click");
        ui.click("two").expect("second click");
    });
    assert!(app.renaming.is_some());
    let _ = app.update(Message::Escape);
    let _ = app.update(Message::SelectWorkspace(3));
    assert!(!is_old(&app.workspaces[1].record, now));
}

#[test]
fn a_workspace_with_terminals_counts_as_open_until_they_end() {
    let mut app = with_workspaces(&["one", "two"]);
    let now = crate::usage::now();
    app.workspaces[0].record.opened = Some(now - WEEK - 60);
    app.save();
    assert!(app.store.load().workspaces[0].opened.is_some_and(|opened| opened >= now), "a restart finds it just opened");
    let id = app.active_tabs().expect("tabs").active().id;
    app.close_tab(id);
    assert!(!is_old(&app.workspaces[0].record, now));
}

#[test]
fn a_bookmark_has_a_tile_but_no_group_and_no_level() {
    let mut app = with_workspaces(&["one"]);
    app.workspaces[0].record.ssh = crate::ssh::SshBookmark::parse("me@example.com").ok();
    group(&mut app, GroupMessage::Menu(ItemMenu::Workspace(1)));
    let mut ui = ui(&app);
    assert!(ui.find(RENAME).is_ok());
    assert!(ui.find(MOVE).is_err() && ui.find(LEVEL).is_err());
}

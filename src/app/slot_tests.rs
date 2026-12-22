//! Dragging workspaces to other slots of the sidebar, with Shift held.

use super::*;
use crate::app::slots::{List, SlotMessage, Spot};

fn slot(app: &mut App, message: SlotMessage) {
    let _ = app.update(Message::Slots(message));
}

fn folder(slot: u32) -> Spot {
    Spot { list: List::Folders, slot: Some(slot) }
}

fn order(app: &App) -> Vec<Option<String>> {
    crate::app::slots::layout(&app.workspaces, List::Folders).into_iter().map(|index| index.map(|index| app.workspaces[index].record.name.clone())).collect()
}

#[test]
fn shift_and_a_drag_move_a_workspace_and_leave_its_slot_empty() {
    let mut app = super::workspaces::with_workspaces(&["one", "two", "three"]);
    // The subscription hears Shift, which the simulator does not run.
    slot(&mut app, SlotMessage::Shift(true));
    let three = ui(&app).find("three").expect("three").bounds();
    apply(&mut app, |ui| {
        ui.point_at(three.center());
        ui.simulate([moved(three.center()), press(Button::Left)]);
    });
    assert_eq!(app.slot_drag.map(|drag| drag.id), Some(3), "the workspace is picked up");
    // The list now ends in an empty slot, below the last workspace.
    let below = Point::new(three.center().x, three.center().y + 30.0);
    apply(&mut app, |ui| {
        ui.point_at(below);
        ui.simulate([moved(below)]);
    });
    assert_eq!(app.slot_drag.and_then(|drag| drag.over), Some(folder(3)));
    slot(&mut app, SlotMessage::Drop);
    assert!(app.slot_drag.is_none());
    let name = |name: &str| Some(name.to_owned());
    assert_eq!(order(&app), [name("one"), name("two"), None, name("three")]);
    let _ = ui(&app);
    // The places survive a restart.
    let saved = app.store.load().workspaces.iter().map(|record| (record.id, record.slot)).collect::<Vec<_>>();
    assert_eq!(saved, [(1, 0), (2, 1), (3, 3)]);
}

#[test]
fn the_active_workspace_stays_active_while_others_move() {
    let mut app = super::workspaces::with_workspaces(&["one", "two", "three"]);
    let _ = app.update(Message::SelectWorkspace(2));
    slot(&mut app, SlotMessage::Start(1));
    slot(&mut app, SlotMessage::Over(folder(2)));
    slot(&mut app, SlotMessage::Leave(folder(1)));
    slot(&mut app, SlotMessage::Drop);
    let name = |name: &str| Some(name.to_owned());
    assert_eq!(order(&app), [None, name("two"), name("one"), name("three")]);
    assert_eq!(app.active_workspace().map(|workspace| workspace.record.id), Some(2));
    // Stepping follows the slots.
    let _ = app.update(Message::SelectWorkspace(1));
    app.step_workspace(true);
    assert_eq!(app.active_workspace().map(|workspace| workspace.record.name.as_str()), Some("three"));
}

#[test]
fn a_drop_outside_any_slot_changes_nothing_and_a_gap_closes() {
    let mut app = super::workspaces::with_workspaces(&["one", "two"]);
    slot(&mut app, SlotMessage::Start(1));
    slot(&mut app, SlotMessage::Over(folder(3)));
    slot(&mut app, SlotMessage::Leave(folder(3)));
    slot(&mut app, SlotMessage::Drop);
    let name = |name: &str| Some(name.to_owned());
    assert_eq!(order(&app), [name("one"), name("two")]);
    slot(&mut app, SlotMessage::Start(2));
    slot(&mut app, SlotMessage::Over(folder(3)));
    slot(&mut app, SlotMessage::Drop);
    assert_eq!(order(&app), [name("one"), None, None, name("two")]);
    assert!(ui(&app).find("two").is_ok());
    slot(&mut app, SlotMessage::CloseGap { list: List::Folders, slot: 1 });
    assert_eq!(order(&app), [name("one"), None, name("two")]);
    // A new workspace goes after the last slot.
    let _ = app.update(Message::StartAddWorkspace);
    let _ = app.update(Message::PathChanged(std::env::temp_dir().display().to_string()));
    let _ = app.update(Message::FormIsolation(Isolation::Full));
    let _ = app.update(Message::SubmitWorkspace);
    assert_eq!(order(&app).len(), 4);
    assert!(order(&app)[3].is_some());
}

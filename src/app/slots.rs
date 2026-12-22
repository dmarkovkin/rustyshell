//! The places of workspaces in the sidebar. Each list, folders and SSH bookmarks, is a column of
//! numbered slots: a workspace keeps its slot, and the slots between may stay empty, which
//! groups the workspaces around them. Holding Shift, a workspace is dragged to another slot.

use super::{App, Message, Workspace};
use crate::store::WorkspaceRecord;

#[derive(Debug, Clone)]
pub enum SlotMessage {
    /// Whether Shift is held, which turns the workspaces into handles to drag.
    Shift(bool),
    /// A workspace is picked up.
    Start(u64),
    /// The cursor came over a slot of the dragged workspace's list.
    Over(u32),
    /// The cursor left a slot.
    Leave(u32),
    /// The button came up: the workspace goes to the slot under the cursor, if any.
    Drop,
    /// Takes an empty slot out, so the workspaces below it move up one.
    CloseGap { remote: bool, slot: u32 },
}

/// A workspace being dragged, and the slot it would land in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotDrag {
    pub id: u64,
    pub over: Option<u32>,
}

/// Whether a record belongs to the list of SSH bookmarks.
fn remote(record: &WorkspaceRecord) -> bool {
    record.ssh.is_some()
}

/// What the slot functions need of a list entry.
pub trait Slotted {
    fn record(&self) -> &WorkspaceRecord;
    fn record_mut(&mut self) -> &mut WorkspaceRecord;
}

impl Slotted for WorkspaceRecord {
    fn record(&self) -> &WorkspaceRecord {
        self
    }
    fn record_mut(&mut self) -> &mut WorkspaceRecord {
        self
    }
}

impl Slotted for Workspace {
    fn record(&self) -> &WorkspaceRecord {
        &self.record
    }
    fn record_mut(&mut self) -> &mut WorkspaceRecord {
        &mut self.record
    }
}

/// Puts the workspaces in the order of their slots, folders before bookmarks.
pub fn sort<T: Slotted>(items: &mut [T]) {
    items.sort_by_key(|item| (remote(item.record()), item.record().slot));
}

/// Gives every workspace a slot of its own, keeping their order and the gaps between them. A
/// list saved before slots existed has every slot at 0, and comes out as 0, 1, 2…
pub fn normalize<T: Slotted>(items: &mut [T]) {
    sort(items);
    let mut last: [Option<u32>; 2] = [None, None];
    for item in items.iter_mut() {
        let list = usize::from(remote(item.record()));
        let record = item.record_mut();
        if let Some(previous) = last[list] {
            record.slot = record.slot.max(previous + 1);
        }
        last[list] = Some(record.slot);
    }
}

/// The slot after the last one of a list, where a new workspace goes.
pub fn next_slot<T: Slotted>(items: &[T], is_remote: bool) -> u32 {
    items.iter().filter(|item| remote(item.record()) == is_remote).map(|item| item.record().slot + 1).max().unwrap_or(0)
}

/// The slots a list shows: each holds the index of its workspace, or none for an empty one.
pub fn layout<T: Slotted>(items: &[T], is_remote: bool) -> Vec<Option<usize>> {
    let mut slots = Vec::new();
    for (index, item) in items.iter().enumerate().filter(|(_, item)| remote(item.record()) == is_remote) {
        let slot = item.record().slot as usize;
        if slots.len() <= slot {
            slots.resize(slot + 1, None);
        }
        slots[slot] = Some(index);
    }
    slots
}

/// Moves a workspace to `target`. Its own slot is left empty. A workspace already there moves
/// down one, and so do those below it up to the first empty slot, which they fill.
pub fn move_to<T: Slotted>(items: &mut [T], id: u64, target: u32) -> bool {
    let Some(moving) = items.iter().position(|item| item.record().id == id) else { return false };
    let list = remote(items[moving].record());
    if items[moving].record().slot == target {
        return false;
    }
    let mut taken: Vec<u32> = items
        .iter()
        .filter(|item| remote(item.record()) == list && item.record().id != id)
        .map(|item| item.record().slot)
        .collect();
    taken.sort_unstable();
    // The run of filled slots from the target down, which moves to make room.
    let mut end = target;
    while taken.binary_search(&end).is_ok() {
        end += 1;
    }
    for item in items.iter_mut() {
        let record = item.record_mut();
        if remote(record) == list && record.id != id && (target..end).contains(&record.slot) {
            record.slot += 1;
        }
    }
    items[moving].record_mut().slot = target;
    sort(items);
    true
}

/// Takes an empty slot out of a list. A slot that holds a workspace stays.
pub fn close_gap<T: Slotted>(items: &mut [T], is_remote: bool, slot: u32) -> bool {
    let in_list = |item: &T| remote(item.record()) == is_remote;
    if items.iter().any(|item| in_list(item) && item.record().slot == slot) {
        return false;
    }
    let mut changed = false;
    for item in items.iter_mut().filter(|item| in_list(item)) {
        let record = item.record_mut();
        if record.slot > slot {
            record.slot -= 1;
            changed = true;
        }
    }
    changed
}

impl App {
    /// Sorts the workspaces by their slots, keeping the same one active.
    pub(super) fn arrange(&mut self) {
        let active = self.active_workspace().map(|workspace| workspace.record.id);
        sort(&mut self.workspaces);
        self.active = active.and_then(|id| self.workspaces.iter().position(|workspace| workspace.record.id == id));
    }

    pub(super) fn slot_message(&mut self, message: SlotMessage) {
        match message {
            SlotMessage::Shift(held) => self.shift_held = held,
            SlotMessage::Start(id) => {
                self.close_forms();
                self.slot_drag = Some(SlotDrag { id, over: None });
            }
            SlotMessage::Over(slot) => {
                if let Some(drag) = &mut self.slot_drag {
                    drag.over = Some(slot);
                }
            }
            SlotMessage::Leave(slot) => {
                if let Some(drag) = self.slot_drag.as_mut().filter(|drag| drag.over == Some(slot)) {
                    drag.over = None;
                }
            }
            SlotMessage::Drop => {
                if let Some(SlotDrag { id, over: Some(slot) }) = self.slot_drag.take() {
                    let active = self.active_workspace().map(|workspace| workspace.record.id);
                    if move_to(&mut self.workspaces, id, slot) {
                        self.active = active.and_then(|id| self.workspaces.iter().position(|workspace| workspace.record.id == id));
                        self.save();
                    }
                }
                self.slot_drag = None;
            }
            SlotMessage::CloseGap { remote, slot } => {
                if close_gap(&mut self.workspaces, remote, slot) {
                    self.save();
                }
            }
        }
    }

    /// Whether a workspace is being dragged to another slot.
    pub(super) fn dragging_slot(&self) -> bool {
        self.slot_drag.is_some()
    }
}

pub fn send(message: SlotMessage) -> Message {
    Message::Slots(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn record(id: u64, slot: u32, remote: bool) -> WorkspaceRecord {
        let ssh = remote.then(|| crate::ssh::SshBookmark::parse("host").expect("bookmark"));
        WorkspaceRecord { id, name: id.to_string(), directory: PathBuf::from("/tmp"), isolation: Default::default(), ssh, env: Vec::new(), access: Default::default(), slot, collapsed: false }
    }

    fn slots(items: &[WorkspaceRecord], remote: bool) -> Vec<Option<u64>> {
        layout(items, remote).into_iter().map(|index| index.map(|index| items[index].id)).collect()
    }

    #[test]
    fn a_list_from_before_slots_keeps_its_order() {
        let mut items = vec![record(1, 0, false), record(2, 0, true), record(3, 0, false), record(4, 0, false)];
        normalize(&mut items);
        assert_eq!(slots(&items, false), [Some(1), Some(3), Some(4)]);
        assert_eq!(slots(&items, true), [Some(2)]);
    }

    #[test]
    fn gaps_survive_and_clashes_are_resolved() {
        let mut items = vec![record(1, 0, false), record(2, 3, false), record(3, 3, false)];
        normalize(&mut items);
        assert_eq!(slots(&items, false), [Some(1), None, None, Some(2), Some(3)]);
        assert_eq!(next_slot(&items, false), 5);
        assert_eq!(next_slot(&items, true), 0);
    }

    #[test]
    fn a_workspace_moved_to_an_empty_slot_leaves_its_own_empty() {
        let mut items = vec![record(1, 0, false), record(2, 1, false), record(3, 2, false)];
        assert!(move_to(&mut items, 3, 4));
        assert_eq!(slots(&items, false), [Some(1), Some(2), None, None, Some(3)]);
        assert!(move_to(&mut items, 1, 2));
        assert_eq!(slots(&items, false), [None, Some(2), Some(1), None, Some(3)]);
    }

    #[test]
    fn a_taken_slot_makes_room_down_to_the_next_gap() {
        let mut items = vec![record(1, 0, false), record(2, 1, false), record(3, 2, false), record(4, 4, false), record(5, 0, true)];
        assert!(move_to(&mut items, 4, 1));
        assert_eq!(slots(&items, false), [Some(1), Some(4), Some(2), Some(3)]);
        assert_eq!(slots(&items, true), [Some(5)], "the other list stays");
        assert!(move_to(&mut items, 1, 3));
        assert_eq!(slots(&items, false), [None, Some(4), Some(2), Some(1), Some(3)]);
        assert!(!move_to(&mut items, 1, 3), "the same slot changes nothing");
    }

    #[test]
    fn only_an_empty_slot_closes() {
        let mut items = vec![record(1, 0, false), record(2, 2, false), record(3, 5, false)];
        assert!(!close_gap(&mut items, false, 2));
        assert!(close_gap(&mut items, false, 1));
        assert_eq!(slots(&items, false), [Some(1), Some(2), None, None, Some(3)]);
    }
}

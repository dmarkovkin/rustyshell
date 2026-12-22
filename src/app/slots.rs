//! The places of workspaces in the sidebar. Each list, those outside a group, those of a group
//! and the SSH bookmarks, is a column of numbered slots: a workspace keeps its slot, and the
//! slots between may stay empty. Holding Shift, a workspace is dragged to another slot or into
//! another list.

use std::collections::HashMap;

use super::{App, Message, Workspace};
use crate::store::{WorkspaceGroup, WorkspaceRecord};
use crate::tile::Hue;

/// A list of the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum List {
    /// The workspaces outside any group.
    Folders,
    Group(u64),
    Bookmarks,
}

impl List {
    pub fn of(record: &WorkspaceRecord) -> Self {
        match (&record.ssh, record.group) {
            (Some(_), _) => Self::Bookmarks,
            (None, Some(group)) => Self::Group(group),
            (None, None) => Self::Folders,
        }
    }

    /// The lists in the order the sidebar shows them.
    pub fn all(groups: &[WorkspaceGroup]) -> Vec<Self> {
        let groups = groups.iter().map(|group| Self::Group(group.id));
        groups.chain([Self::Folders, Self::Bookmarks]).collect()
    }

    /// Whether a workspace of the other list may move to this one. Bookmarks stay among
    /// themselves.
    pub fn takes(self, from: Self) -> bool {
        (self == Self::Bookmarks) == (from == Self::Bookmarks)
    }
}

/// Where a workspace may land: a slot of a list or, without one, the end of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub list: List,
    pub slot: Option<u32>,
}

#[derive(Debug, Clone)]
pub enum SlotMessage {
    /// Whether Shift is held, which turns the workspaces into handles to drag.
    Shift(bool),
    /// A workspace is picked up.
    Start(u64),
    /// The cursor came over a place that takes the dragged workspace.
    Over(Spot),
    /// The cursor left it.
    Leave(Spot),
    /// The button came up: the workspace goes to the place under the cursor, if any.
    Drop,
    /// Takes an empty slot out, so the workspaces below it move up one.
    CloseGap { list: List, slot: u32 },
}

/// A workspace being dragged, and where it would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotDrag {
    pub id: u64,
    pub over: Option<Spot>,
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

/// Puts the workspaces in the order the sidebar shows them.
pub fn sort<T: Slotted>(items: &mut [T], groups: &[WorkspaceGroup]) {
    let ranks: HashMap<List, usize> = List::all(groups).into_iter().zip(0..).collect();
    items.sort_by_key(|item| (ranks.get(&List::of(item.record())).copied(), item.record().slot));
}

/// Gives every workspace a slot of its own, keeping their order and the gaps between them. A
/// list saved before slots existed has every slot at 0, and comes out as 0, 1, 2… A workspace
/// of a group that does not exist is in none.
pub fn normalize<T: Slotted>(items: &mut [T], groups: &[WorkspaceGroup]) {
    for record in items.iter_mut().map(Slotted::record_mut) {
        let known = |id: &u64| record.ssh.is_none() && groups.iter().any(|group| group.id == *id);
        record.group = record.group.filter(known);
    }
    sort(items, groups);
    let mut last: HashMap<List, u32> = HashMap::new();
    for record in items.iter_mut().map(Slotted::record_mut) {
        let list = List::of(record);
        if let Some(previous) = last.get(&list) {
            record.slot = record.slot.max(previous + 1);
        }
        last.insert(list, record.slot);
    }
}

/// Gives every tile without a color one that differs from its neighbors'.
pub fn color<T: Slotted>(items: &mut [T]) {
    let mut used: Vec<Hue> = items.iter().filter_map(|item| item.record().hue).collect();
    for index in 0..items.len() {
        if items[index].record().hue.is_none() {
            let hue_of = |index: usize| items.get(index).and_then(|item| item.record().hue);
            let hue = Hue::pick(&used, [index.checked_sub(1).and_then(hue_of), hue_of(index + 1)]);
            used.push(hue);
            items[index].record_mut().hue = Some(hue);
        }
    }
}

/// The slot after the last one of a list, where a new workspace goes.
pub fn next_slot<T: Slotted>(items: &[T], list: List) -> u32 {
    items.iter().map(Slotted::record).filter(|record| List::of(record) == list).map(|record| record.slot + 1).max().unwrap_or(0)
}

/// The slots a list shows: each holds the index of its workspace, or none for an empty one.
pub fn layout<T: Slotted>(items: &[T], list: List) -> Vec<Option<usize>> {
    let mut slots = Vec::new();
    for (index, item) in items.iter().enumerate().filter(|(_, item)| List::of(item.record()) == list) {
        let slot = item.record().slot as usize;
        if slots.len() <= slot {
            slots.resize(slot + 1, None);
        }
        slots[slot] = Some(index);
    }
    slots
}

/// Moves a workspace to `target`. In its own list its slot is left empty, and in another one
/// the slot closes behind it. A workspace already at the target moves down one, and so do those
/// below it up to the first empty slot, which they fill.
pub fn move_to<T: Slotted>(items: &mut [T], groups: &[WorkspaceGroup], id: u64, target: Spot) -> bool {
    let Some(moving) = items.iter().position(|item| item.record().id == id) else { return false };
    let (from, own) = (List::of(items[moving].record()), items[moving].record().slot);
    let last = from == target.list && own + 1 == next_slot(items, from);
    let slot = target.slot.unwrap_or_else(|| if last { own } else { next_slot(items, target.list) });
    if !target.list.takes(from) || (from, own) == (target.list, slot) {
        return false;
    }
    let mut taken: Vec<u32> = items
        .iter()
        .map(Slotted::record)
        .filter(|record| List::of(record) == target.list && record.id != id)
        .map(|record| record.slot)
        .collect();
    taken.sort_unstable();
    // The run of filled slots from the target down, which moves to make room.
    let mut end = slot;
    while taken.binary_search(&end).is_ok() {
        end += 1;
    }
    for record in items.iter_mut().map(Slotted::record_mut) {
        if List::of(record) == target.list && record.id != id && (slot..end).contains(&record.slot) {
            record.slot += 1;
        }
    }
    let record = items[moving].record_mut();
    record.slot = slot;
    record.group = match target.list {
        List::Group(group) => Some(group),
        List::Folders | List::Bookmarks => None,
    };
    if from != target.list {
        close_gap(items, from, own);
    }
    sort(items, groups);
    true
}

/// Takes an empty slot out of a list. A slot that holds a workspace stays.
pub fn close_gap<T: Slotted>(items: &mut [T], list: List, slot: u32) -> bool {
    let in_list = |item: &T| List::of(item.record()) == list;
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
    /// Changes the workspaces' places with the same one staying active, and saves what changed.
    pub(super) fn rearrange(&mut self, change: impl FnOnce(&mut [Workspace], &[WorkspaceGroup]) -> bool) {
        let active = self.active_workspace().map(|workspace| workspace.record.id);
        if change(&mut self.workspaces, &self.groups) {
            self.active = active.and_then(|id| self.workspaces.iter().position(|workspace| workspace.record.id == id));
            self.save();
        }
    }

    pub(super) fn slot_message(&mut self, message: SlotMessage) {
        match message {
            SlotMessage::Shift(held) => self.shift_held = held,
            SlotMessage::Start(id) => {
                self.close_forms();
                self.slot_drag = Some(SlotDrag { id, over: None });
            }
            SlotMessage::Over(spot) => {
                if let Some(drag) = &mut self.slot_drag {
                    drag.over = Some(spot);
                }
            }
            SlotMessage::Leave(spot) => {
                if let Some(drag) = self.slot_drag.as_mut().filter(|drag| drag.over == Some(spot)) {
                    drag.over = None;
                }
            }
            SlotMessage::Drop => {
                if let Some(SlotDrag { id, over: Some(spot) }) = self.slot_drag.take() {
                    self.rearrange(|workspaces, groups| move_to(workspaces, groups, id, spot));
                }
            }
            SlotMessage::CloseGap { list, slot } => self.rearrange(|workspaces, _| close_gap(workspaces, list, slot)),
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

    fn record(id: u64, slot: u32, remote: bool) -> WorkspaceRecord {
        let ssh = remote.then(|| crate::ssh::SshBookmark::parse("host").expect("bookmark"));
        WorkspaceRecord { id, name: id.to_string(), ssh, slot, ..Default::default() }
    }

    fn slots(items: &[WorkspaceRecord], remote: bool) -> Vec<Option<u64>> {
        listed(items, if remote { List::Bookmarks } else { List::Folders })
    }

    fn listed(items: &[WorkspaceRecord], list: List) -> Vec<Option<u64>> {
        layout(items, list).into_iter().map(|index| index.map(|index| items[index].id)).collect()
    }

    fn folder(slot: u32) -> Spot {
        Spot { list: List::Folders, slot: Some(slot) }
    }

    fn group(id: u64) -> WorkspaceGroup {
        WorkspaceGroup { id, name: id.to_string(), collapsed: false }
    }

    #[test]
    fn a_workspace_changes_its_list_and_its_slot_closes() {
        let groups = [group(7), group(8)];
        let mut items: Vec<_> = (0..4).map(|slot| record(u64::from(slot) + 1, slot, false)).collect();
        items.push(record(9, 0, true));
        assert!(move_to(&mut items, &groups, 2, Spot { list: List::Group(8), slot: None }));
        assert!(move_to(&mut items, &groups, 3, Spot { list: List::Group(8), slot: Some(0) }));
        assert_eq!(slots(&items, false), [Some(1), Some(4)]);
        assert_eq!(listed(&items, List::Group(8)), [Some(3), Some(2)]);
        assert!(move_to(&mut items, &groups, 4, Spot { list: List::Group(7), slot: None }));
        assert_eq!(items.iter().map(|item| item.id).collect::<Vec<_>>(), [4, 3, 2, 1, 9], "groups come first, bookmarks last");
        assert!(!move_to(&mut items, &groups, 2, Spot { list: List::Group(8), slot: None }), "it is the last already");
        assert!(move_to(&mut items, &groups, 3, Spot { list: List::Folders, slot: None }));
        assert_eq!((slots(&items, false), listed(&items, List::Group(8))), (vec![Some(1), Some(3)], vec![Some(2)]));
        assert!(!move_to(&mut items, &groups, 9, Spot { list: List::Folders, slot: None }), "a bookmark stays among bookmarks");
        assert!(!move_to(&mut items, &groups, 1, Spot { list: List::Bookmarks, slot: Some(0) }));
    }

    #[test]
    fn a_group_that_does_not_exist_holds_nothing() {
        let mut items = vec![record(1, 0, false), record(2, 0, false), record(3, 0, true)];
        (items[0].group, items[1].group, items[2].group) = (Some(5), Some(7), Some(7));
        normalize(&mut items, &[group(7)]);
        assert_eq!((slots(&items, false), listed(&items, List::Group(7)), slots(&items, true)), (vec![Some(1)], vec![Some(2)], vec![Some(3)]));
    }

    #[test]
    fn neighbors_get_different_colors_and_a_given_one_stays() {
        let mut items: Vec<_> = (0..13).map(|slot| record(u64::from(slot), slot, false)).collect();
        items[1].hue = Some(Hue::Blue);
        color(&mut items);
        let hues: Vec<_> = items.iter().map(|item| item.hue.expect("a color")).collect();
        assert_eq!(hues[1], Hue::Blue);
        assert!(hues.windows(2).all(|pair| pair[0] != pair[1]), "{hues:?}");
        color(&mut items);
        assert_eq!(hues, items.iter().filter_map(|item| item.hue).collect::<Vec<_>>());
    }

    #[test]
    fn a_list_from_before_slots_keeps_its_order() {
        let mut items = vec![record(1, 0, false), record(2, 0, true), record(3, 0, false), record(4, 0, false)];
        normalize(&mut items, &[]);
        assert_eq!(slots(&items, false), [Some(1), Some(3), Some(4)]);
        assert_eq!(slots(&items, true), [Some(2)]);
    }

    #[test]
    fn gaps_survive_and_clashes_are_resolved() {
        let mut items = vec![record(1, 0, false), record(2, 3, false), record(3, 3, false)];
        normalize(&mut items, &[]);
        assert_eq!(slots(&items, false), [Some(1), None, None, Some(2), Some(3)]);
        assert_eq!(next_slot(&items, List::Folders), 5);
        assert_eq!(next_slot(&items, List::Bookmarks), 0);
    }

    #[test]
    fn a_workspace_moved_to_an_empty_slot_leaves_its_own_empty() {
        let mut items = vec![record(1, 0, false), record(2, 1, false), record(3, 2, false)];
        assert!(move_to(&mut items, &[], 3, folder(4)));
        assert_eq!(slots(&items, false), [Some(1), Some(2), None, None, Some(3)]);
        assert!(move_to(&mut items, &[], 1, folder(2)));
        assert_eq!(slots(&items, false), [None, Some(2), Some(1), None, Some(3)]);
    }

    #[test]
    fn a_taken_slot_makes_room_down_to_the_next_gap() {
        let mut items = vec![record(1, 0, false), record(2, 1, false), record(3, 2, false), record(4, 4, false), record(5, 0, true)];
        assert!(move_to(&mut items, &[], 4, folder(1)));
        assert_eq!(slots(&items, false), [Some(1), Some(4), Some(2), Some(3)]);
        assert_eq!(slots(&items, true), [Some(5)], "the other list stays");
        assert!(move_to(&mut items, &[], 1, folder(3)));
        assert_eq!(slots(&items, false), [None, Some(4), Some(2), Some(1), Some(3)]);
        assert!(!move_to(&mut items, &[], 1, folder(3)), "the same slot changes nothing");
    }

    #[test]
    fn only_an_empty_slot_closes() {
        let mut items = vec![record(1, 0, false), record(2, 2, false), record(3, 5, false)];
        assert!(!close_gap(&mut items, List::Folders, 2));
        assert!(close_gap(&mut items, List::Folders, 1));
        assert_eq!(slots(&items, false), [Some(1), Some(2), None, None, Some(3)]);
    }
}

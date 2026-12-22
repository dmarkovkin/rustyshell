//! Scrolls a list so that one of its parts comes into view.

use iced::advanced::widget::{Id, Operation, operation};
use iced::widget::operation::AbsoluteOffset;
use iced::{Rectangle, Task, Vector};

use super::Message;

struct Reveal {
    list_id: Id,
    item_id: Id,
    above: f32,
    /// Where the list shows, and how far it is scrolled.
    list: Option<(Rectangle, f32)>,
    item: Option<Rectangle>,
}

/// How far to scroll so that all of the item shows, or its start with `above` before it if it
/// is too tall for the list.
fn offset(list: Rectangle, scrolled: f32, item: Rectangle, above: f32) -> f32 {
    let bottom = item.y + item.height - list.y - list.height;
    let top = item.y - list.y - above;
    scrolled.max(bottom).min(top).max(0.0)
}

impl Operation<Message> for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.item_id) {
            self.item = Some(bounds);
        }
    }

    fn scrollable(&mut self, id: Option<&Id>, bounds: Rectangle, _: Rectangle, translation: Vector, _: &mut dyn operation::Scrollable) {
        if id == Some(&self.list_id) {
            self.list = Some((bounds, translation.y));
        }
    }

    fn finish(&self) -> operation::Outcome<Message> {
        let (Some((list, scrolled)), Some(item)) = (self.list, self.item) else { return operation::Outcome::None };
        let offset = AbsoluteOffset { x: None, y: Some(offset(list, scrolled, item, self.above)) };
        operation::Outcome::Chain(Box::new(operation::scrollable::scroll_to(self.list_id.clone(), offset)))
    }
}

/// Scrolls `list` until `item` shows, with `above` of what stands before it.
pub fn reveal(list: Id, item: Id, above: f32) -> Task<Message> {
    iced::advanced::widget::operate(Reveal { list_id: list, item_id: item, above, list: None, item: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_scrolls_only_as_far_as_the_item_needs() {
        let area = |y, height| Rectangle { x: 0.0, y, width: 200.0, height };
        let list = area(100.0, 400.0);
        assert_eq!(offset(list, 0.0, area(200.0, 150.0), 34.0), 0.0, "in view already");
        assert_eq!(offset(list, 0.0, area(450.0, 150.0), 34.0), 100.0, "its end comes into view");
        assert_eq!(offset(list, 0.0, area(450.0, 900.0), 34.0), 316.0, "its start stays, with what is above");
        assert_eq!(offset(list, 500.0, area(450.0, 150.0), 34.0), 316.0, "back to an item above");
    }
}

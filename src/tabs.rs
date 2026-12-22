//! An ordered list of tabs with one active tab.

pub struct Tabs<T> {
    items: Vec<T>,
    active: usize,
}

impl<T> Tabs<T> {
    pub fn new(first: T) -> Self {
        Self { items: vec![first], active: 0 }
    }

    /// Adds a tab after the last one and makes it active.
    pub fn push(&mut self, item: T) {
        self.items.push(item);
        self.active = self.items.len() - 1;
    }

    /// Removes a tab and returns whether any remain.
    ///
    /// A closed active tab hands over to its right neighbor, or to the left at the end.
    /// The last tab stays in place, as this list is never empty. The owner drops the list.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.items.len() {
            return true;
        }
        if self.items.len() == 1 {
            return false;
        }
        self.items.remove(index);
        if index < self.active || self.active == self.items.len() {
            self.active -= 1;
        }
        true
    }

    pub fn select(&mut self, index: usize) {
        if index < self.items.len() {
            self.active = index;
        }
    }

    pub fn next(&mut self) {
        self.active = (self.active + 1) % self.items.len();
    }

    pub fn previous(&mut self) {
        self.active = (self.active + self.items.len() - 1) % self.items.len();
    }

    pub fn get_mut(&mut self, index: usize) -> &mut T {
        &mut self.items[index]
    }

    #[cfg(test)]
    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> &T {
        &self.items[self.active]
    }

    pub fn active_mut(&mut self) -> &mut T {
        &mut self.items[self.active]
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.items.iter_mut()
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }

    pub fn position(&self, matches: impl Fn(&T) -> bool) -> Option<usize> {
        self.items.iter().position(matches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three() -> Tabs<char> {
        let mut tabs = Tabs::new('a');
        tabs.push('b');
        tabs.push('c');
        tabs
    }

    #[test]
    fn a_new_tab_becomes_active() {
        assert_eq!(*three().active(), 'c');
    }

    #[test]
    fn closing_the_active_tab_selects_its_right_neighbor() {
        let mut tabs = three();
        tabs.select(1);
        assert!(tabs.remove(1));
        assert_eq!(*tabs.active(), 'c');
    }

    #[test]
    fn closing_the_last_position_selects_the_left_neighbor() {
        let mut tabs = three();
        assert!(tabs.remove(2));
        assert_eq!(*tabs.active(), 'b');
    }

    #[test]
    fn closing_an_earlier_tab_keeps_the_active_one() {
        let mut tabs = three();
        assert!(tabs.remove(0));
        assert_eq!(*tabs.active(), 'c');
    }

    #[test]
    fn closing_a_later_tab_keeps_the_active_one() {
        let mut tabs = three();
        tabs.select(0);
        assert!(tabs.remove(2));
        assert_eq!(*tabs.active(), 'a');
    }

    #[test]
    fn closing_the_only_tab_reports_none_left_and_keeps_it_drawable() {
        let mut tabs = Tabs::new('a');
        assert!(!tabs.remove(0));
        assert_eq!(*tabs.active(), 'a');
    }

    #[test]
    fn navigation_wraps_around() {
        let mut tabs = three();
        tabs.next();
        assert_eq!(*tabs.active(), 'a');
        tabs.previous();
        assert_eq!(*tabs.active(), 'c');
    }
}

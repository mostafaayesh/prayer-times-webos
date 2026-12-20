//! Remote-key navigation: maps `webos_wayland` keys onto [`NavKey`] and moves a
//! [`FocusList`] with wrap-around.

use webos_wayland::RemoteKey;

/// Navigation intent of one remote key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavKey {
    /// Directional up.
    Up,
    /// Directional down.
    Down,
    /// Directional left.
    Left,
    /// Directional right.
    Right,
    /// The OK / select key.
    Ok,
    /// The back key.
    Back,
    /// Any other key; ignored by navigation.
    Other,
}

impl NavKey {
    /// Map a remote key to its navigation intent.
    pub fn from_remote(key: RemoteKey) -> Self {
        match key {
            RemoteKey::Up => Self::Up,
            RemoteKey::Down => Self::Down,
            RemoteKey::Left => Self::Left,
            RemoteKey::Right => Self::Right,
            RemoteKey::Ok => Self::Ok,
            RemoteKey::Back => Self::Back,
            _ => Self::Other,
        }
    }
}

/// Outcome of handing a [`NavKey`] to a [`FocusList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListAction {
    /// The focus index changed.
    Moved,
    /// OK was pressed on the focused item.
    Activated,
    /// Back was pressed.
    Cancelled,
    /// The key did not affect the list.
    None,
}

/// A focus cursor over `len` items.
///
/// A vertical list moves on [`NavKey::Up`] and [`NavKey::Down`]; a horizontal list
/// moves on [`NavKey::Left`] and [`NavKey::Right`]. Movement wraps at both ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusList {
    index: usize,
    len: usize,
    horizontal: bool,
}

impl FocusList {
    /// A vertical list of `len` items with focus on the first.
    pub fn vertical(len: usize) -> Self {
        Self {
            index: 0,
            len,
            horizontal: false,
        }
    }

    /// A horizontal list of `len` items with focus on the first.
    pub fn horizontal(len: usize) -> Self {
        Self {
            index: 0,
            len,
            horizontal: true,
        }
    }

    /// Alias of [`FocusList::vertical`].
    pub fn new(len: usize) -> Self {
        Self::vertical(len)
    }

    /// Index of the focused item.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Number of items.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the list has no items.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Focus `index`, clamped to the last item. An empty list keeps index 0.
    pub fn set_index(&mut self, index: usize) {
        self.index = index.min(self.len.saturating_sub(1));
    }

    /// Change the item count, clamping the focus into range.
    pub fn set_len(&mut self, len: usize) {
        self.len = len;
        self.set_index(self.index);
    }

    /// Apply one key press and report what happened.
    ///
    /// [`NavKey::Ok`] returns [`ListAction::Activated`] and [`NavKey::Back`] returns
    /// [`ListAction::Cancelled`], even for an empty list. Movement on an empty list
    /// or a key on the other axis returns [`ListAction::None`]. A move that does not
    /// change the index (a one-item list) also returns `None`.
    pub fn handle(&mut self, key: NavKey) -> ListAction {
        match key {
            NavKey::Ok => ListAction::Activated,
            NavKey::Back => ListAction::Cancelled,
            NavKey::Up | NavKey::Down if !self.horizontal => self.step(key == NavKey::Down),
            NavKey::Left | NavKey::Right if self.horizontal => self.step(key == NavKey::Right),
            _ => ListAction::None,
        }
    }

    fn step(&mut self, forward: bool) -> ListAction {
        if self.len == 0 {
            return ListAction::None;
        }
        let next = if forward {
            (self.index + 1) % self.len
        } else {
            (self.index + self.len - 1) % self.len
        };
        if next == self.index {
            return ListAction::None;
        }
        self.index = next;
        ListAction::Moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_keys_map_to_nav_keys() {
        assert_eq!(NavKey::from_remote(RemoteKey::Up), NavKey::Up);
        assert_eq!(NavKey::from_remote(RemoteKey::Right), NavKey::Right);
        assert_eq!(NavKey::from_remote(RemoteKey::Ok), NavKey::Ok);
        assert_eq!(NavKey::from_remote(RemoteKey::Back), NavKey::Back);
        assert_eq!(NavKey::from_remote(RemoteKey::Home), NavKey::Other);
    }

    #[test]
    fn vertical_list_wraps_both_ways() {
        let mut list = FocusList::vertical(3);
        assert_eq!(list.handle(NavKey::Up), ListAction::Moved);
        assert_eq!(list.index(), 2);
        assert_eq!(list.handle(NavKey::Down), ListAction::Moved);
        assert_eq!(list.index(), 0);
    }

    #[test]
    fn horizontal_keys_only_move_horizontal_lists() {
        let mut vertical = FocusList::vertical(3);
        assert_eq!(vertical.handle(NavKey::Right), ListAction::None);
        let mut horizontal = FocusList::horizontal(3);
        assert_eq!(horizontal.handle(NavKey::Right), ListAction::Moved);
        assert_eq!(horizontal.index(), 1);
        assert_eq!(horizontal.handle(NavKey::Down), ListAction::None);
    }

    #[test]
    fn ok_and_back_report_actions() {
        let mut list = FocusList::new(2);
        assert_eq!(list.handle(NavKey::Ok), ListAction::Activated);
        assert_eq!(list.handle(NavKey::Back), ListAction::Cancelled);
        assert_eq!(list.handle(NavKey::Other), ListAction::None);
    }

    #[test]
    fn empty_and_single_lists_do_not_move() {
        let mut empty = FocusList::new(0);
        assert!(empty.is_empty());
        assert_eq!(empty.handle(NavKey::Down), ListAction::None);
        let mut single = FocusList::new(1);
        assert_eq!(single.handle(NavKey::Down), ListAction::None);
        assert_eq!(single.index(), 0);
    }

    #[test]
    fn set_index_and_len_clamp() {
        let mut list = FocusList::new(5);
        list.set_index(9);
        assert_eq!(list.index(), 4);
        list.set_len(2);
        assert_eq!(list.index(), 1);
        assert_eq!(list.len(), 2);
    }
}

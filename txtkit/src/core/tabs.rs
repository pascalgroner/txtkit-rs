//! Order of the tabs (pinned ones first) and the list of files closed lately (R-3).

use std::path::PathBuf;

/// Closed files remembered until the program quits.
pub const CLOSED_MAX: usize = 20;

/// The index nearest to `want` for a tab joining `len` tabs of which the first `pinned` are
/// pinned: pinned tabs stay in front, the others behind them.
pub fn place(pinned: usize, len: usize, want: usize, pin: bool) -> usize {
    if pin {
        want.min(pinned)
    } else {
        want.clamp(pinned, len)
    }
}

/// Where tab `from` ends up when asked to move to `to`: it stays in its group.
pub fn clamp_move(pinned: usize, len: usize, from: usize, to: usize) -> usize {
    if from < pinned {
        to.min(pinned - 1)
    } else {
        to.clamp(pinned, len - 1)
    }
}

/// The index after the move for a tab dropped into gap `gap` (0 = before the first tab).
pub fn drop_index(pinned: usize, len: usize, from: usize, gap: usize) -> usize {
    clamp_move(pinned, len, from, if gap > from { gap - 1 } else { gap })
}

/// A file whose tab was closed.
pub struct Closed {
    pub path: PathBuf,
    pub index: usize,
    pub anchor: usize,
    pub head: usize,
    pub pinned: bool,
}

/// The files closed lately, latest last.
#[derive(Default)]
pub struct ClosedList(Vec<Closed>);

impl ClosedList {
    pub fn push(&mut self, c: Closed) {
        self.0.retain(|x| x.path != c.path);
        self.0.push(c);
        if self.0.len() > CLOSED_MAX {
            self.0.remove(0);
        }
    }

    pub fn pop(&mut self) -> Option<Closed> {
        self.0.pop()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(name: &str) -> Closed {
        Closed { path: name.into(), index: 0, anchor: 0, head: 0, pinned: false }
    }

    #[test]
    fn r3_new_and_reopened_tabs_stay_in_their_group() {
        // Two pinned of five tabs: an unpinned tab never lands among them.
        assert_eq!(place(2, 5, 1, false), 2);
        assert_eq!(place(2, 5, 4, false), 4);
        assert_eq!(place(2, 5, 9, false), 5);
        // A pinned one never lands behind them.
        assert_eq!(place(2, 5, 4, true), 2);
        assert_eq!(place(2, 5, 0, true), 0);
    }

    #[test]
    fn r3_moving_stops_at_the_pinned_boundary() {
        assert_eq!(clamp_move(2, 5, 1, 2), 1);
        assert_eq!(clamp_move(2, 5, 1, 0), 0);
        assert_eq!(clamp_move(2, 5, 2, 0), 2);
        assert_eq!(clamp_move(2, 5, 4, 7), 4);
    }

    #[test]
    fn r3_dropping_into_a_gap_gives_the_index_after_the_move() {
        // Gap 0 is before the first tab, gap `len` after the last.
        assert_eq!(drop_index(0, 4, 0, 4), 3);
        assert_eq!(drop_index(0, 4, 0, 1), 0);
        assert_eq!(drop_index(0, 4, 3, 1), 1);
        assert_eq!(drop_index(2, 4, 0, 4), 1);
        assert_eq!(drop_index(2, 4, 3, 0), 2);
    }

    #[test]
    fn r3_closed_list_returns_the_latest_first_and_keeps_twenty() {
        let mut list = ClosedList::default();
        for n in 0..25 {
            list.push(closed(&format!("f{n}")));
        }
        assert_eq!(list.len(), CLOSED_MAX);
        assert_eq!(list.pop().unwrap().path, PathBuf::from("f24"));
        // A file closed again moves to the top instead of showing twice.
        list.push(closed("f10"));
        assert_eq!(list.len(), CLOSED_MAX - 1);
        assert_eq!(list.pop().unwrap().path, PathBuf::from("f10"));
    }
}

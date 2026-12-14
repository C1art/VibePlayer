//! Splitting the trimmed clip into pieces that are each kept or dropped.

use crate::Ticks;

/// Splits inside the clip, and which of the pieces between them are dropped. A piece is
/// named by the split it starts at, or by none for the one starting at the in point, so
/// moving the in and out points doesn't change which pieces are dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pieces {
    /// Sorted, without repeats.
    splits: Vec<Ticks>,
    /// Splits whose following piece is dropped.
    dropped: Vec<Ticks>,
    /// The piece before the first split is dropped.
    first_dropped: bool,
}

/// One piece of the clip, between two splits or the in and out points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start: Ticks,
    pub end: Ticks,
    pub kept: bool,
}

impl Pieces {
    pub fn splits(&self) -> &[Ticks] {
        &self.splits
    }

    /// Splits the piece at `at` in two; both halves keep its kept or dropped state.
    pub fn split_at(&mut self, at: Ticks) {
        let Err(index) = self.splits.binary_search(&at) else {
            return;
        };
        let dropped = !self.is_kept(self.owner(at));
        self.splits.insert(index, at);
        if dropped {
            self.dropped.push(at);
        }
    }

    /// Removes the split at `at`; the piece after it joins the one before, taking its state.
    pub fn remove_split(&mut self, at: Ticks) {
        self.splits.retain(|&split| split != at);
        self.dropped.retain(|&split| split != at);
    }

    /// Moves the split at `from` towards `to`, staying between its neighbours; the piece after
    /// it stays kept or dropped. Returns where it landed.
    pub fn move_split(&mut self, from: Ticks, to: Ticks) -> Ticks {
        let Ok(index) = self.splits.binary_search(&from) else {
            return from;
        };
        let mut to = to;
        if let Some(previous) = index.checked_sub(1).map(|i| self.splits[i]) {
            to = to.max(previous + Ticks(1));
        }
        if let Some(&next) = self.splits.get(index + 1) {
            to = to.min(next - Ticks(1));
        }
        self.splits[index] = to;
        for dropped in &mut self.dropped {
            if *dropped == from {
                *dropped = to;
            }
        }
        to
    }

    /// The split nearest to `at` within `reach`, if any.
    pub fn split_near(&self, at: Ticks, reach: Ticks) -> Option<Ticks> {
        self.splits
            .iter()
            .copied()
            .filter(|split| (*split - at).0.abs() <= reach.0)
            .min_by_key(|split| (*split - at).0.abs())
    }

    /// Keeps or drops the piece that `at` falls in.
    pub fn set_kept(&mut self, at: Ticks, kept: bool) {
        match self.owner(at) {
            None => self.first_dropped = !kept,
            Some(split) => {
                self.dropped.retain(|&s| s != split);
                if !kept {
                    self.dropped.push(split);
                }
            }
        }
    }

    /// Whether the piece that `at` falls in is kept.
    pub fn kept_at(&self, at: Ticks) -> bool {
        self.is_kept(self.owner(at))
    }

    /// The pieces between the in point `start` and the out point `end`.
    pub fn pieces(&self, start: Ticks, end: Ticks) -> Vec<Piece> {
        if end <= start {
            return Vec::new();
        }
        let inner = self
            .splits
            .iter()
            .copied()
            .filter(|&split| split > start && split < end);
        let bounds: Vec<Ticks> = std::iter::once(start)
            .chain(inner)
            .chain(std::iter::once(end))
            .collect();
        bounds
            .windows(2)
            .map(|pair| Piece {
                start: pair[0],
                end: pair[1],
                kept: self.kept_at(pair[0]),
            })
            .collect()
    }

    /// The kept stretches between `start` and `end`, neighbouring kept pieces joined: these
    /// are what gets exported.
    pub fn kept(&self, start: Ticks, end: Ticks) -> Vec<(Ticks, Ticks)> {
        let mut ranges: Vec<(Ticks, Ticks)> = Vec::new();
        for piece in self.pieces(start, end).into_iter().filter(|p| p.kept) {
            match ranges.last_mut() {
                Some(last) if last.1 == piece.start => last.1 = piece.end,
                _ => ranges.push((piece.start, piece.end)),
            }
        }
        ranges
    }

    /// Whether the clip is anything more than the stretch between the in and out points.
    pub fn is_split(&self) -> bool {
        !self.splits.is_empty()
    }

    /// The split a piece containing `at` starts at, or `None` for the first piece.
    fn owner(&self, at: Ticks) -> Option<Ticks> {
        self.splits.iter().copied().take_while(|&s| s <= at).last()
    }

    fn is_kept(&self, owner: Option<Ticks>) -> bool {
        match owner {
            None => !self.first_dropped,
            Some(split) => !self.dropped.contains(&split),
        }
    }

    /// Rebuilds pieces from saved splits and dropped markers.
    pub fn from_parts(mut splits: Vec<Ticks>, dropped: Vec<Ticks>, first_dropped: bool) -> Pieces {
        splits.sort();
        splits.dedup();
        let dropped = dropped.into_iter().filter(|d| splits.contains(d)).collect();
        Pieces {
            splits,
            dropped,
            first_dropped,
        }
    }

    /// The parts to save: splits, the splits whose pieces are dropped, and whether the first
    /// piece is.
    pub fn parts(&self) -> (&[Ticks], &[Ticks], bool) {
        (&self.splits, &self.dropped, self.first_dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(seconds: i64) -> Ticks {
        Ticks(seconds * 1_000_000)
    }

    #[test]
    fn dropping_a_middle_piece_leaves_two_kept_stretches() {
        let mut pieces = Pieces::default();
        pieces.split_at(t(3));
        pieces.split_at(t(6));
        pieces.set_kept(t(4), false);
        assert_eq!(pieces.kept(t(0), t(10)), vec![(t(0), t(3)), (t(6), t(10))]);
    }

    #[test]
    fn a_moved_split_keeps_its_piece_dropped_and_stops_at_its_neighbours() {
        let mut pieces = Pieces::default();
        pieces.split_at(t(3));
        pieces.split_at(t(6));
        pieces.set_kept(t(7), false);
        assert_eq!(pieces.move_split(t(6), t(2)), t(3) + Ticks(1));
        assert!(!pieces.kept_at(t(5)));
        assert!(pieces.kept_at(t(1)));
    }

    #[test]
    fn neighbouring_kept_pieces_export_as_one_stretch() {
        let mut pieces = Pieces::default();
        pieces.split_at(t(3));
        pieces.split_at(t(6));
        assert_eq!(pieces.kept(t(0), t(10)), vec![(t(0), t(10))]);
    }

    #[test]
    fn moving_the_in_point_keeps_which_pieces_are_dropped() {
        let mut pieces = Pieces::default();
        pieces.split_at(t(5));
        pieces.set_kept(t(1), false);
        // The first piece stays dropped however its start moves.
        assert_eq!(pieces.kept(t(2), t(10)), vec![(t(5), t(10))]);
        // An in point past the split starts inside the second piece, which is kept.
        assert_eq!(pieces.kept(t(7), t(10)), vec![(t(7), t(10))]);
    }

    #[test]
    fn splitting_a_dropped_piece_drops_both_halves() {
        let mut pieces = Pieces::default();
        pieces.split_at(t(4));
        pieces.set_kept(t(5), false);
        pieces.split_at(t(7));
        assert_eq!(pieces.kept(t(0), t(10)), vec![(t(0), t(4))]);
    }

    #[test]
    fn removing_a_split_joins_its_piece_to_the_one_before() {
        let mut pieces = Pieces::default();
        pieces.split_at(t(4));
        pieces.set_kept(t(5), false);
        pieces.remove_split(t(4));
        assert_eq!(pieces.kept(t(0), t(10)), vec![(t(0), t(10))]);
    }

    #[test]
    fn splits_outside_the_clip_are_ignored() {
        let mut pieces = Pieces::default();
        pieces.split_at(t(1));
        pieces.split_at(t(9));
        let shown = pieces.pieces(t(2), t(8));
        assert_eq!(shown.len(), 1);
        assert_eq!((shown[0].start, shown[0].end), (t(2), t(8)));
    }

    #[test]
    fn saved_parts_rebuild_the_same_pieces() {
        let mut pieces = Pieces::default();
        pieces.split_at(t(3));
        pieces.split_at(t(6));
        pieces.set_kept(t(0), false);
        pieces.set_kept(t(7), false);
        let (splits, dropped, first) = pieces.parts();
        let rebuilt = Pieces::from_parts(splits.to_vec(), dropped.to_vec(), first);
        assert_eq!(rebuilt.kept(t(0), t(10)), vec![(t(3), t(6))]);
    }
}

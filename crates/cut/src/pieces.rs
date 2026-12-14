//! Splitting the trimmed clip into pieces, each kept or dropped and with its own edits.

use crate::Ticks;

/// Splits inside the clip and the state of the piece after each. A piece belongs to the split
/// it starts at, or to none for the one starting at the in point, so moving the in and out
/// points doesn't change which piece is which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pieces<T> {
    /// Sorted, without repeats.
    splits: Vec<Ticks>,
    /// One more than the splits: the piece before the first, then the one after each.
    parts: Vec<Part<T>>,
}

/// What is decided for one piece.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part<T> {
    pub kept: bool,
    pub edits: T,
}

/// One piece of the clip, between two splits or the in and out points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece<T> {
    pub start: Ticks,
    pub end: Ticks,
    pub kept: bool,
    pub edits: T,
}

impl<T: Default> Default for Pieces<T> {
    fn default() -> Pieces<T> {
        Pieces {
            splits: Vec::new(),
            parts: vec![Part {
                kept: true,
                edits: T::default(),
            }],
        }
    }
}

impl<T: Clone + Default> Pieces<T> {
    pub fn splits(&self) -> &[Ticks] {
        &self.splits
    }

    /// Splits the piece at `at` in two; both halves keep its state.
    pub fn split_at(&mut self, at: Ticks) {
        let Err(index) = self.splits.binary_search(&at) else {
            return;
        };
        let part = self.parts[index].clone();
        self.splits.insert(index, at);
        self.parts.insert(index + 1, part);
    }

    /// Removes the split at `at`; the piece after it joins the one before, taking its state.
    pub fn remove_split(&mut self, at: Ticks) {
        if let Ok(index) = self.splits.binary_search(&at) {
            self.splits.remove(index);
            self.parts.remove(index + 1);
        }
    }

    /// Moves the split at `from` towards `to`, staying between its neighbours; the piece after
    /// it keeps its state. Returns where it landed.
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
        to
    }

    /// Keeps or drops the piece that `at` falls in.
    pub fn set_kept(&mut self, at: Ticks, kept: bool) {
        let index = self.index_at(at);
        self.parts[index].kept = kept;
    }

    /// Whether the piece that `at` falls in is kept.
    pub fn kept_at(&self, at: Ticks) -> bool {
        self.parts[self.index_at(at)].kept
    }

    /// The edits of the piece that `at` falls in.
    pub fn edits_at(&self, at: Ticks) -> &T {
        &self.parts[self.index_at(at)].edits
    }

    pub fn edits_at_mut(&mut self, at: Ticks) -> &mut T {
        let index = self.index_at(at);
        &mut self.parts[index].edits
    }

    /// Every piece's edits, those outside the in and out points too.
    pub fn all_edits_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.parts.iter_mut().map(|part| &mut part.edits)
    }

    /// The pieces between the in point `start` and the out point `end`.
    pub fn pieces(&self, start: Ticks, end: Ticks) -> Vec<Piece<T>> {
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
            .map(|pair| {
                let part = &self.parts[self.index_at(pair[0])];
                Piece {
                    start: pair[0],
                    end: pair[1],
                    kept: part.kept,
                    edits: part.edits.clone(),
                }
            })
            .collect()
    }

    /// The kept stretches between `start` and `end`, neighbouring kept pieces joined.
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

    /// The part a time falls in: the one after the last split at or before it.
    fn index_at(&self, at: Ticks) -> usize {
        self.splits.partition_point(|&split| split <= at)
    }

    /// Rebuilds pieces from saved splits and the state of each piece; with the wrong number
    /// of parts every piece gets the first one's.
    pub fn from_parts(mut splits: Vec<Ticks>, parts: Vec<Part<T>>) -> Pieces<T> {
        let sorted = splits.windows(2).all(|pair| pair[0] < pair[1]);
        if !sorted || parts.len() != splits.len() + 1 {
            splits.sort();
            splits.dedup();
            let first = parts.into_iter().next().unwrap_or(Part {
                kept: true,
                edits: T::default(),
            });
            let parts = vec![first; splits.len() + 1];
            return Pieces { splits, parts };
        }
        Pieces { splits, parts }
    }

    /// The splits and the state of each piece, to save.
    pub fn parts(&self) -> (&[Ticks], &[Part<T>]) {
        (&self.splits, &self.parts)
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
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(3));
        pieces.split_at(t(6));
        pieces.set_kept(t(4), false);
        assert_eq!(pieces.kept(t(0), t(10)), vec![(t(0), t(3)), (t(6), t(10))]);
    }

    #[test]
    fn a_moved_split_keeps_its_piece_dropped_and_stops_at_its_neighbours() {
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(3));
        pieces.split_at(t(6));
        pieces.set_kept(t(7), false);
        assert_eq!(pieces.move_split(t(6), t(2)), t(3) + Ticks(1));
        assert!(!pieces.kept_at(t(5)));
        assert!(pieces.kept_at(t(1)));
    }

    #[test]
    fn neighbouring_kept_pieces_export_as_one_stretch() {
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(3));
        pieces.split_at(t(6));
        assert_eq!(pieces.kept(t(0), t(10)), vec![(t(0), t(10))]);
    }

    #[test]
    fn moving_the_in_point_keeps_which_pieces_are_dropped() {
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(5));
        pieces.set_kept(t(1), false);
        // The first piece stays dropped however its start moves.
        assert_eq!(pieces.kept(t(2), t(10)), vec![(t(5), t(10))]);
        // An in point past the split starts inside the second piece, which is kept.
        assert_eq!(pieces.kept(t(7), t(10)), vec![(t(7), t(10))]);
    }

    #[test]
    fn splitting_a_dropped_piece_drops_both_halves() {
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(4));
        pieces.set_kept(t(5), false);
        pieces.split_at(t(7));
        assert_eq!(pieces.kept(t(0), t(10)), vec![(t(0), t(4))]);
    }

    #[test]
    fn removing_a_split_joins_its_piece_to_the_one_before() {
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(4));
        pieces.set_kept(t(5), false);
        pieces.remove_split(t(4));
        assert_eq!(pieces.kept(t(0), t(10)), vec![(t(0), t(10))]);
    }

    #[test]
    fn splits_outside_the_clip_are_ignored() {
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(1));
        pieces.split_at(t(9));
        let shown = pieces.pieces(t(2), t(8));
        assert_eq!(shown.len(), 1);
        assert_eq!((shown[0].start, shown[0].end), (t(2), t(8)));
    }

    #[test]
    fn saved_parts_rebuild_the_same_pieces() {
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(3));
        pieces.split_at(t(6));
        pieces.set_kept(t(0), false);
        pieces.set_kept(t(7), false);
        *pieces.edits_at_mut(t(4)) = 2;
        let (splits, parts) = pieces.parts();
        let rebuilt = Pieces::from_parts(splits.to_vec(), parts.to_vec());
        assert_eq!(rebuilt, pieces);
    }

    #[test]
    fn a_split_piece_gives_its_edits_to_both_halves() {
        let mut pieces: Pieces<i32> = Pieces::default();
        pieces.split_at(t(5));
        *pieces.edits_at_mut(t(6)) = 7;
        pieces.split_at(t(8));
        assert_eq!(*pieces.edits_at(t(9)), 7);
        assert_eq!(*pieces.edits_at(t(1)), 0);
        pieces.remove_split(t(5));
        assert_eq!(*pieces.edits_at(t(6)), 0);
    }
}

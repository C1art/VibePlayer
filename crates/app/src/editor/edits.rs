//! The clip's pieces, crop and speed.

use ::export::{PieceLayout, VideoEdits};
use cut::{Aspect, Crop, Piece, Pieces, Ticks};
use media::Speed;

use super::{Editor, keyframes};

impl Editor {
    /// The pieces between the start and end, in player microseconds.
    pub fn pieces(&self) -> Vec<Piece> {
        self.pieces.pieces(self.start, self.end)
    }

    /// The stretches that get exported, neighbouring kept pieces joined.
    pub fn kept_ranges(&self) -> Vec<(Ticks, Ticks)> {
        self.pieces.kept(self.start, self.end)
    }

    /// Splits between the start and end.
    pub fn splits(&self) -> Vec<Ticks> {
        self.pieces
            .splits()
            .iter()
            .copied()
            .filter(|&split| split > self.start && split < self.end)
            .collect()
    }

    /// Splits the piece under `at`, on its nearest keyframe when snapping is on. Returns
    /// where the split landed, if there was a piece to split.
    pub fn split_at(&mut self, at: Ticks) -> Option<Ticks> {
        if at <= self.start || at >= self.end {
            return None;
        }
        let piece = self
            .pieces()
            .into_iter()
            .find(|piece| piece.start <= at && at < piece.end)?;
        let at = self.snap_split(at, piece.start, piece.end);
        if at <= piece.start || self.pieces.splits().contains(&at) {
            return None;
        }
        self.pieces.split_at(at);
        self.result = None;
        Some(at)
    }

    pub fn move_split(&mut self, from: Ticks, to: Ticks) {
        let splits = self.splits();
        let index = splits.iter().position(|&split| split == from);
        let low = index
            .and_then(|i| i.checked_sub(1))
            .map_or(self.start, |i| splits[i]);
        let high = index
            .and_then(|i| splits.get(i + 1).copied())
            .unwrap_or(self.end);
        let to = self
            .snap_split(to, low, high)
            .clamp(self.start + Ticks(1), self.end - Ticks(1));
        self.pieces.move_split(from, to);
        self.result = None;
    }

    /// Where a split aimed at `target` between `low` and `high` lands: on the nearest
    /// keyframe between them when snapping is on, so the piece after it starts losslessly.
    fn snap_split(&self, target: Ticks, low: Ticks, high: Ticks) -> Ticks {
        if !self.snap_to_keyframes {
            return target;
        }
        keyframes::nearest_between(
            self.index.keyframes(),
            self.to_stream(target),
            self.to_stream(low),
            self.to_stream(high),
        )
        .map_or(target, |k| self.to_position(k))
    }

    pub fn remove_split(&mut self, at: Ticks) {
        self.pieces.remove_split(at);
        self.result = None;
    }

    pub fn clear_splits(&mut self) {
        self.pieces = Pieces::default();
        self.result = None;
    }

    /// Keeps or drops the piece under `at`. Returns whether it is now kept.
    pub fn toggle_piece(&mut self, at: Ticks) -> bool {
        let kept = !self.pieces.kept_at(at);
        self.pieces.set_kept(at, kept);
        self.result = None;
        kept
    }

    pub fn kept_at(&self, at: Ticks) -> bool {
        self.pieces.kept_at(at)
    }

    /// How the kept stretches come out; one stretch is always one file.
    pub fn piece_layout(&self) -> PieceLayout {
        if self.kept_ranges().len() > 1 {
            self.layout
        } else {
            PieceLayout::Joined
        }
    }

    pub fn frame_size(&self) -> Option<(u32, u32)> {
        self.frame_size
    }

    pub fn crop(&self) -> Option<Crop> {
        self.crop
    }

    /// Sets the crop, kept inside the picture; the whole picture is no crop.
    pub fn set_crop(&mut self, crop: Option<Crop>) {
        let Some((width, height)) = self.frame_size else {
            return;
        };
        let crop = crop
            .map(|crop| crop.fitted(width, height))
            .filter(|crop| !crop.is_full(width, height));
        if crop != self.crop {
            self.crop = crop;
            self.result = None;
        }
    }

    /// Holds the crop to `aspect`, reshaping the current one around its center.
    pub fn set_aspect(&mut self, aspect: Aspect) {
        self.aspect = aspect;
        let Some((width, height)) = self.frame_size else {
            return;
        };
        if aspect != Aspect::Free {
            let current = self.crop.unwrap_or(Crop::full(width, height));
            self.set_crop(Some(current.with_aspect(aspect, width, height)));
        }
    }

    pub fn speed(&self) -> Speed {
        self.speed
    }

    pub fn set_speed(&mut self, speed: Speed) {
        if speed != self.speed {
            self.speed = speed;
            self.result = None;
        }
    }

    pub fn video_edits(&self) -> VideoEdits {
        VideoEdits {
            crop: self.crop,
            speed: self.speed,
            quality: self.quality,
        }
    }

    /// Whether the export re-encodes the whole video (and the audio) for crop or speed.
    pub fn reencodes(&self) -> bool {
        self.video_edits().reencodes()
    }

    /// Whether the in and out points or the pieces differ from the whole file.
    pub fn trimmed(&self) -> bool {
        self.start > Ticks::ZERO || self.end < self.duration || !self.splits().is_empty()
    }

    /// Whether anything would make the export differ from the source.
    pub fn is_edited(&self) -> bool {
        self.trimmed() || self.reencodes() || !self.audio.is_none()
    }
}

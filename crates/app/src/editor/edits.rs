//! The clip's pieces and each one's crop and speed; the tools edit the piece under the
//! playhead.

use ::export::PieceLayout;
use cut::{Aspect, Crop, Piece, Ticks};
use media::Speed;

use super::state::EditState;
use super::{Editor, PieceEdits, keyframes};

/// Room for the frame shown after a seek, which can start just before the time sought.
pub const PREVIEW_SLACK: Ticks = Ticks(40_000);

/// The settings each piece has its own of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceSetting {
    Crop,
    Speed,
    Audio,
}

impl Editor {
    pub fn start(&self) -> Ticks {
        self.state.start
    }

    pub fn end(&self) -> Ticks {
        self.state.end
    }

    /// The pieces between the start and end, in player microseconds.
    pub fn pieces(&self) -> Vec<Piece<PieceEdits>> {
        self.state.pieces.pieces(self.state.start, self.state.end)
    }

    /// The stretches that get exported, neighbouring kept pieces joined.
    pub fn kept_ranges(&self) -> Vec<(Ticks, Ticks)> {
        self.state.pieces.kept(self.state.start, self.state.end)
    }

    /// Where playing in preview mode starts over: the first kept piece, once the playhead
    /// is past the last one.
    pub fn preview_restart(&self, position: Ticks) -> Option<Ticks> {
        let ranges = self.kept_ranges();
        let past_all = ranges
            .iter()
            .all(|&(_, end)| position + PREVIEW_SLACK >= end);
        ranges.first().map(|&(start, _)| start).filter(|_| past_all)
    }

    /// The edited piece's number and how many there are, when there are several.
    pub fn piece_number(&self) -> Option<(usize, usize)> {
        let pieces = self.pieces();
        let index = pieces
            .iter()
            .rposition(|piece| piece.start <= self.focus)
            .unwrap_or(0);
        (pieces.len() > 1).then_some((index + 1, pieces.len()))
    }

    /// Splits between the start and end.
    pub fn splits(&self) -> Vec<Ticks> {
        self.state
            .pieces
            .splits()
            .iter()
            .copied()
            .filter(|&split| split > self.state.start && split < self.state.end)
            .collect()
    }

    /// Splits the piece under `at`, on its nearest keyframe when snapping is on. Returns
    /// where the split landed, if there was a piece to split.
    pub fn split_at(&mut self, at: Ticks) -> Option<Ticks> {
        if at <= self.state.start || at >= self.state.end {
            return None;
        }
        let piece = self
            .pieces()
            .into_iter()
            .find(|piece| piece.start <= at && at < piece.end)?;
        let at = self.snap_split(at, piece.start, piece.end);
        if at <= piece.start || self.state.pieces.splits().contains(&at) {
            return None;
        }
        self.state.pieces.split_at(at);
        self.result = None;
        Some(at)
    }

    pub fn move_split(&mut self, from: Ticks, to: Ticks) {
        let splits = self.splits();
        let index = splits.iter().position(|&split| split == from);
        let low = index
            .and_then(|i| i.checked_sub(1))
            .map_or(self.state.start, |i| splits[i]);
        let high = index
            .and_then(|i| splits.get(i + 1).copied())
            .unwrap_or(self.state.end);
        let to = self
            .snap_split(to, low, high)
            .clamp(self.state.start + Ticks(1), self.state.end - Ticks(1));
        let landed = self.state.pieces.move_split(from, to);
        if self.selected_split == Some(from) {
            self.selected_split = Some(landed);
        }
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
        self.state.pieces.remove_split(at);
        if self.selected_split == Some(at) {
            self.selected_split = None;
        }
        self.result = None;
    }

    /// Removes the split last clicked. Returns whether there was one.
    pub fn remove_selected_split(&mut self) -> bool {
        match self
            .selected_split
            .filter(|split| self.splits().contains(split))
        {
            Some(split) => {
                self.remove_split(split);
                true
            }
            None => false,
        }
    }

    pub fn selected_split(&self) -> Option<Ticks> {
        self.selected_split
    }

    pub fn select_split(&mut self, split: Option<Ticks>) {
        self.selected_split = split;
    }

    /// Keeps or drops the piece under `at`. Returns whether it is now kept.
    pub fn toggle_piece(&mut self, at: Ticks) -> bool {
        let kept = !self.state.pieces.kept_at(at);
        self.state.pieces.set_kept(at, kept);
        self.result = None;
        kept
    }

    pub fn kept_at(&self, at: Ticks) -> bool {
        self.state.pieces.kept_at(at)
    }

    pub fn layout(&self) -> PieceLayout {
        self.state.layout
    }

    pub fn set_layout(&mut self, layout: PieceLayout) {
        self.state.layout = layout;
        self.result = None;
    }

    /// How the kept stretches come out; one stretch is always one file.
    pub fn piece_layout(&self) -> PieceLayout {
        if self.kept_ranges().len() > 1 {
            self.state.layout
        } else {
            PieceLayout::Joined
        }
    }

    /// The edits of the piece under the playhead.
    pub fn focused(&self) -> &PieceEdits {
        self.state.pieces.edits_at(self.focus)
    }

    fn focused_mut(&mut self) -> &mut PieceEdits {
        self.result = None;
        self.state.pieces.edits_at_mut(self.focus)
    }

    /// The picture's size in pixels after the editor's turn, the space crops are in.
    pub fn frame_size(&self) -> Option<(u32, u32)> {
        let (width, height) = self.upright_size?;
        Some(if self.state.turn.is_sideways() {
            (height, width)
        } else {
            (width, height)
        })
    }

    /// `crop` kept inside the picture; the whole picture is no crop.
    pub(super) fn fitted_crop(&self, crop: Option<Crop>) -> Option<Crop> {
        let (width, height) = self.frame_size()?;
        crop.map(|crop| crop.fitted(width, height))
            .filter(|crop| !crop.is_full(width, height))
    }

    /// Where the piece under the playhead starts.
    fn focused_start(&self) -> Ticks {
        self.pieces()
            .iter()
            .rfind(|piece| piece.start <= self.focus)
            .map_or(self.state.start, |piece| piece.start)
    }

    /// Whether the crop handles show: the piece is cropped, or cropping was just turned on.
    pub fn is_cropping(&self) -> bool {
        self.crop().is_some() || self.cropping == Some(self.focused_start())
    }

    pub fn set_cropping(&mut self, on: bool) {
        self.cropping = on.then(|| self.focused_start());
    }

    pub fn crop(&self) -> Option<Crop> {
        self.focused().crop
    }

    pub fn set_crop(&mut self, crop: Option<Crop>) {
        let crop = self.fitted_crop(crop);
        if crop != self.crop() {
            self.focused_mut().crop = crop;
        }
    }

    /// Holds the crop to `aspect`, reshaping the current one around its center.
    pub fn set_aspect(&mut self, aspect: Aspect) {
        self.aspect = aspect;
        let Some((width, height)) = self.frame_size() else {
            return;
        };
        if aspect != Aspect::Free {
            let current = self.crop().unwrap_or(Crop::full(width, height));
            self.set_crop(Some(current.with_aspect(aspect, width, height)));
        }
    }

    pub fn speed(&self) -> Speed {
        self.focused().speed
    }

    pub fn set_speed(&mut self, speed: Speed) {
        if speed != self.speed() {
            self.focused_mut().speed = speed;
        }
    }

    /// Whether every piece already has the edited piece's `setting`.
    pub fn matches_everywhere(&self, setting: PieceSetting) -> bool {
        let focused = self.focused();
        self.pieces().iter().all(|piece| match setting {
            PieceSetting::Crop => piece.edits.crop == focused.crop,
            PieceSetting::Speed => piece.edits.speed == focused.speed,
            PieceSetting::Audio => piece.edits.audio == focused.audio,
        })
    }

    /// Gives every piece the edited piece's `setting`.
    pub fn apply_to_all(&mut self, setting: PieceSetting) {
        let focused = self.focused().clone();
        for edits in self.state.pieces.all_edits_mut() {
            match setting {
                PieceSetting::Crop => edits.crop = focused.crop,
                PieceSetting::Speed => edits.speed = focused.speed,
                PieceSetting::Audio => edits.audio = focused.audio.clone(),
            }
        }
        self.result = None;
        self.waveform_view_stale = true;
    }

    /// Whether any kept piece is cropped or sped up or slowed, which re-encodes the video.
    pub fn reencodes(&self) -> bool {
        self.pieces()
            .iter()
            .any(|piece| piece.kept && piece.edits.reencodes_video())
    }

    /// Whether any kept piece has `check` true of its edits.
    pub fn any_kept(&self, check: impl Fn(&PieceEdits) -> bool) -> bool {
        self.pieces()
            .iter()
            .any(|piece| piece.kept && check(&piece.edits))
    }

    /// How long the export lasts, each piece at its speed.
    pub fn output_length(&self) -> Ticks {
        self.pieces()
            .iter()
            .filter(|piece| piece.kept)
            .map(|piece| piece.edits.speed.media_to_wall(piece.end - piece.start))
            .fold(Ticks::ZERO, |sum, length| sum + length)
    }

    /// Whether the in and out points or the pieces differ from the whole file.
    pub fn trimmed(&self) -> bool {
        self.state.start > Ticks::ZERO
            || self.state.end < self.duration
            || !self.splits().is_empty()
    }

    /// Whether anything would make the export differ from the source.
    pub fn is_edited(&self) -> bool {
        self.trimmed()
            || self.any_kept(|edits| edits.reencodes_video() || edits.changes_audio())
            || !self.state.tracks.is_none()
            || self.state.turn != media::Rotation::None
            || self.state.audio_shift != Ticks::ZERO
            || self.state.loudness != ::export::LoudnessChange::Keep
    }

    /// Drops every edit in one step that undo can take back.
    pub fn start_over(&mut self) {
        self.state = EditState::whole(self.duration);
        self.aspect = Aspect::Free;
        self.cropping = None;
        self.after_history_step();
    }

    /// Goes back to before the last change. Returns whether there was one.
    pub fn undo(&mut self) -> bool {
        let undone = self.history.undo(&mut self.state);
        if undone {
            self.after_history_step();
        }
        undone
    }

    /// Goes forward to a change that was undone. Returns whether there was one.
    pub fn redo(&mut self) -> bool {
        let redone = self.history.redo(&mut self.state);
        if redone {
            self.after_history_step();
        }
        redone
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo(&self.state)
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    fn after_history_step(&mut self) {
        self.result = None;
        self.crop_drag = None;
        self.selected_split = None;
        self.waveform_view_stale = true;
    }
}

//! What the user has decided about the clip, and stepping back and forth through it.

use ::export::{LoudnessChange, PieceLayout};
use cut::{Crop, Pieces, Ticks};
use media::{AudioEdits, Rotation, Speed};

/// What is done to one piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PieceEdits {
    /// Of the upright picture.
    pub crop: Option<Crop>,
    pub speed: Speed,
    /// Gain and EQ by track; removing and merging tracks is for the whole clip.
    pub audio: AudioEdits,
}

impl Default for PieceEdits {
    fn default() -> PieceEdits {
        PieceEdits {
            crop: None,
            speed: Speed::NORMAL,
            audio: AudioEdits::default(),
        }
    }
}

impl PieceEdits {
    /// Crop or speed, which re-encode the video.
    pub fn reencodes_video(&self) -> bool {
        self.crop.is_some() || self.speed != Speed::NORMAL
    }

    pub fn changes_audio(&self) -> bool {
        self.audio.iter().any(|(_, edit)| edit.reencodes())
    }
}

/// Everything undo steps through. Positions are player microseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EditState {
    pub start: Ticks,
    pub end: Ticks,
    pub pieces: Pieces<PieceEdits>,
    /// Whether two or more kept stretches come out as one file or several.
    pub layout: PieceLayout,
    /// Which tracks are removed and whether the rest are mixed into one.
    pub tracks: AudioEdits,
    /// On top of the video's own turn.
    pub turn: Rotation,
    /// Microseconds the audio is moved later (earlier when negative) against the picture.
    pub audio_shift: Ticks,
    pub loudness: LoudnessChange,
}

impl EditState {
    pub fn whole(duration: Ticks) -> EditState {
        EditState {
            start: Ticks::ZERO,
            end: duration,
            pieces: Pieces::default(),
            layout: PieceLayout::Joined,
            tracks: AudioEdits::default(),
            turn: Rotation::None,
            audio_shift: Ticks::ZERO,
            loudness: LoudnessChange::Keep,
        }
    }
}

/// Enough to step back through a long session without holding on to much.
const MAX_STEPS: usize = 200;

/// Past and undone states. A change is recorded once it settles, so a drag is one step.
pub(super) struct UndoHistory {
    undo: Vec<EditState>,
    redo: Vec<EditState>,
    settled: EditState,
}

impl UndoHistory {
    pub fn new(state: &EditState) -> UndoHistory {
        UndoHistory {
            undo: Vec::new(),
            redo: Vec::new(),
            settled: state.clone(),
        }
    }

    /// Records `current` as a step if it changed, unless it is still changing (`busy`).
    pub fn observe(&mut self, current: &EditState, busy: bool) {
        if busy || *current == self.settled {
            return;
        }
        let before = std::mem::replace(&mut self.settled, current.clone());
        self.undo.push(before);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Goes back a step. Returns whether there was one.
    pub fn undo(&mut self, current: &mut EditState) -> bool {
        self.observe(current, false);
        let Some(before) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(current, before));
        self.settled = current.clone();
        true
    }

    /// Goes forward a step that was undone. Returns whether there was one.
    pub fn redo(&mut self, current: &mut EditState) -> bool {
        self.observe(current, false);
        let Some(after) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(current, after));
        self.settled = current.clone();
        true
    }

    pub fn can_undo(&self, current: &EditState) -> bool {
        !self.undo.is_empty() || *current != self.settled
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(start: i64) -> EditState {
        EditState {
            start: Ticks(start),
            ..EditState::whole(Ticks(100))
        }
    }

    #[test]
    fn a_change_made_over_several_frames_of_a_drag_undoes_in_one_step() {
        let mut history = UndoHistory::new(&state(0));
        history.observe(&state(10), true);
        history.observe(&state(20), true);
        history.observe(&state(30), false);
        let mut current = state(30);
        assert!(history.undo(&mut current));
        assert_eq!(current, state(0));
        assert!(!history.undo(&mut current));
    }

    #[test]
    fn a_new_change_after_undoing_drops_the_steps_that_could_be_redone() {
        let mut history = UndoHistory::new(&state(0));
        history.observe(&state(10), false);
        let mut current = state(10);
        history.undo(&mut current);
        assert!(history.can_redo());
        current = state(5);
        history.observe(&current, false);
        assert!(!history.redo(&mut current));
        assert_eq!(current, state(5));
    }
}

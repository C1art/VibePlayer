//! Edits to the whole clip: its turn, the audio's timing against the picture, and loudness.

use ::export::LoudnessChange;
use cut::{Aspect, Ticks};
use media::Rotation;

use super::Editor;

/// The furthest the audio can be moved either way.
pub const MAX_AUDIO_SHIFT: Ticks = Ticks(5_000_000);

impl Editor {
    /// The turn on top of the video's own.
    pub fn turn(&self) -> Rotation {
        self.state.turn
    }

    /// Turns the picture a quarter clockwise or counterclockwise, carrying every crop with it.
    pub fn rotate(&mut self, clockwise: bool) {
        let quarters = if clockwise { 1 } else { 3 };
        for _ in 0..quarters {
            let Some((width, height)) = self.frame_size else {
                return;
            };
            for edits in self.state.pieces.all_edits_mut() {
                edits.crop = edits.crop.map(|crop| crop.turned_clockwise(height));
            }
            self.frame_size = Some((height, width));
            self.state.turn = self.state.turn.then(Rotation::Clockwise90);
        }
        self.aspect = match self.aspect {
            Aspect::Wide => Aspect::Tall,
            Aspect::Tall => Aspect::Wide,
            other => other,
        };
        self.crop_drag = None;
        self.result = None;
    }

    /// Microseconds the audio comes later than the picture (earlier when negative).
    pub fn audio_shift(&self) -> Ticks {
        self.state.audio_shift
    }

    pub fn set_audio_shift(&mut self, shift: Ticks) {
        self.state.audio_shift = shift.clamp(Ticks(-MAX_AUDIO_SHIFT.0), MAX_AUDIO_SHIFT);
        self.result = None;
    }

    pub fn normalizes(&self) -> bool {
        self.state.loudness == LoudnessChange::Normalize
    }

    pub fn set_normalize(&mut self, normalize: bool) {
        self.state.loudness = if normalize {
            LoudnessChange::Normalize
        } else {
            LoudnessChange::Keep
        };
        self.result = None;
    }

    pub fn has_subtitles(&self) -> bool {
        self.has_subtitles
    }
}

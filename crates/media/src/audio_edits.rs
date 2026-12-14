//! What the trim editor does to each audio track, shared by its preview and the export.

use std::collections::BTreeMap;

use cut::StreamIndex;

use crate::{Decibels, Equalizer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrackKeep {
    #[default]
    Keep,
    Remove,
}

/// Whether a kept track is heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sound {
    #[default]
    On,
    Muted,
}

/// The edit to one audio track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TrackEdit {
    pub gain: Decibels,
    pub equalizer: Equalizer,
    pub keep: TrackKeep,
    pub sound: Sound,
}

impl TrackEdit {
    pub fn is_removed(&self) -> bool {
        self.keep == TrackKeep::Remove
    }

    /// Kept, but with gain or EQ that only a re-encode can apply.
    pub fn reencodes(&self) -> bool {
        !self.is_removed()
            && (self.gain.0 != 0 || !self.equalizer.is_flat() || self.sound == Sound::Muted)
    }
}

/// Whether the kept audio tracks stay apart in the export or are mixed into one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrackOutput {
    #[default]
    Separate,
    Merged,
}

/// Edits by track, and how the tracks come out; a track without an edit is left as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioEdits {
    tracks: BTreeMap<StreamIndex, TrackEdit>,
    pub output: TrackOutput,
}

impl AudioEdits {
    pub fn get(&self, stream: StreamIndex) -> TrackEdit {
        self.tracks.get(&stream).copied().unwrap_or_default()
    }

    pub fn set(&mut self, stream: StreamIndex, edit: TrackEdit) {
        if edit == TrackEdit::default() {
            self.tracks.remove(&stream);
        } else {
            self.tracks.insert(stream, edit);
        }
    }

    /// Nothing is changed: every track is copied as it is.
    pub fn is_none(&self) -> bool {
        self.tracks.is_empty() && self.output == TrackOutput::Separate
    }

    /// The changed tracks and their edits.
    pub fn iter(&self) -> impl Iterator<Item = (StreamIndex, TrackEdit)> + '_ {
        self.tracks.iter().map(|(stream, edit)| (*stream, *edit))
    }
}

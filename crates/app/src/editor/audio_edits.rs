//! The editor's audio state: each piece's volume and EQ by track, the tracks removed or
//! merged for the whole clip, the track in view, and its waveform.

use cut::StreamIndex;
use library::TrackSession;
use media::{AudioEdits, Decibels, Equalizer, TrackEdit, TrackKeep};
use playback::AudioSelection;

use super::Editor;

impl Editor {
    /// What the player plays with under the playhead: that piece's levels, and the tracks
    /// kept and merged.
    pub fn heard_edits(&self) -> AudioEdits {
        let mut edits = self.state.tracks.clone();
        for (stream, level) in self.focused().audio.iter() {
            let keep = edits.get(stream).keep;
            edits.set(stream, TrackEdit { keep, ..level });
        }
        edits
    }

    /// Which tracks are removed and whether the rest are merged, for the whole clip.
    pub fn track_changes(&self) -> &AudioEdits {
        &self.state.tracks
    }

    pub fn audio_streams(&self) -> &[StreamIndex] {
        &self.audio_streams
    }

    /// Each audio track with its short name and full description.
    pub fn audio_tracks(&self) -> impl Iterator<Item = (StreamIndex, &str, &str)> {
        self.audio_streams
            .iter()
            .zip(&self.audio_labels)
            .map(|(stream, (short, full))| (*stream, short.as_str(), full.as_str()))
    }

    pub fn audio_view(&self) -> AudioSelection {
        self.audio_view
    }

    /// Hears and edits one track, or all of them together.
    pub fn set_audio_view(&mut self, view: AudioSelection) {
        self.audio_view = view;
        self.waveform_view_stale = true;
    }

    fn viewed_tracks(&self) -> Vec<StreamIndex> {
        match self.audio_view {
            AudioSelection::All => self.audio_streams.clone(),
            AudioSelection::Track(stream) => vec![stream],
        }
    }

    /// A track's edit as the controls show it: its level in the edited piece, and whether
    /// the clip keeps it.
    fn track_edit(&self, stream: StreamIndex) -> TrackEdit {
        TrackEdit {
            keep: self.state.tracks.get(stream).keep,
            ..self.focused().audio.get(stream)
        }
    }

    /// The edit the audio controls show: the viewed track's, or the first track's for all.
    pub fn shown_edit(&self) -> TrackEdit {
        self.viewed_tracks()
            .first()
            .map(|stream| self.track_edit(*stream))
            .unwrap_or_default()
    }

    /// Some kept piece changes the level or EQ of a viewed track.
    pub fn viewed_level_changes(&self) -> bool {
        let viewed = self.viewed_tracks();
        self.any_kept(|piece| {
            viewed
                .iter()
                .any(|stream| piece.audio.get(*stream).reencodes())
        })
    }

    /// The viewed tracks have different edits, so the controls show only the first's.
    pub fn viewed_edits_differ(&self) -> bool {
        let mut edits = self.viewed_tracks().into_iter().map(|s| self.track_edit(s));
        let first = edits.next();
        edits.any(|edit| Some(edit) != first)
    }

    /// Changes the viewed track, or every track when all are in view: its level in the
    /// edited piece, and whether the whole clip keeps it.
    pub fn edit_audio(&mut self, change: impl Fn(&mut TrackEdit)) {
        for stream in self.viewed_tracks() {
            let mut edit = self.track_edit(stream);
            change(&mut edit);
            let keep = TrackEdit {
                keep: edit.keep,
                ..TrackEdit::default()
            };
            self.state.tracks.set(stream, keep);
            let level = TrackEdit {
                keep: TrackKeep::Keep,
                ..edit
            };
            self.state
                .pieces
                .edits_at_mut(self.focus)
                .audio
                .set(stream, level);
        }
        self.result = None;
        self.waveform_view_stale = true;
    }

    /// The tracks in view are rewritten on export even unchanged, losslessly (FLAC).
    pub fn rewrites_losslessly(&self) -> bool {
        self.viewed_tracks()
            .iter()
            .any(|stream| self.lossless_rewrites.contains(stream))
    }

    pub fn merges_tracks(&self) -> bool {
        self.state.tracks.output == media::TrackOutput::Merged
    }

    /// Mixes the kept tracks into one on export, or keeps them apart.
    pub fn set_merge_tracks(&mut self, merge: bool) {
        self.state.tracks.output = if merge {
            media::TrackOutput::Merged
        } else {
            media::TrackOutput::Separate
        };
        self.result = None;
    }

    /// Lets the player be heard as the export will be: the viewed tracks, with their edits.
    pub fn preview_audio(&mut self, player: &mut playback::Player) {
        let heard = self.heard_edits();
        player.set_audio_edits(heard.clone());
        self.previewed = Some((self.speed(), heard));
        if player.opened().and_then(|o| o.audio) != Some(self.audio_view) {
            player.select_audio(self.audio_view);
        }
    }

    /// The loudness of the viewed tracks; for all of them, of those kept.
    pub fn waveform(&self) -> &[f32] {
        &self.waveform_view
    }

    pub(super) fn refresh_waveform_view(&mut self) {
        let Some(waveform) = &self.waveform else {
            return;
        };
        let viewed = self.viewed_tracks();
        let kept: Vec<StreamIndex> = viewed
            .iter()
            .copied()
            .filter(|stream| !self.state.tracks.get(*stream).is_removed())
            .collect();
        let shown = if kept.is_empty() { &viewed } else { &kept };
        self.waveform_view = waveform.peaks(shown);
        self.waveform_view_stale = false;
    }

    pub fn keyframes_complete(&self) -> bool {
        self.index.is_complete()
    }
}

pub(super) fn track_edit(track: &TrackSession) -> TrackEdit {
    let [bass, mid, treble] = track.equalizer;
    TrackEdit {
        gain: Decibels(track.gain),
        equalizer: Equalizer {
            bass: Decibels(bass),
            mid: Decibels(mid),
            treble: Decibels(treble),
        },
        keep: if track.remove {
            TrackKeep::Remove
        } else {
            TrackKeep::Keep
        },
    }
}

/// For the log: what happens to each edited audio track.
pub(super) fn describe_audio(edits: &AudioEdits) -> String {
    if edits.is_none() {
        return "copied".into();
    }
    let tracks = edits
        .iter()
        .map(|(stream, edit)| {
            let what = if edit.is_removed() {
                "removed"
            } else if edit.reencodes() {
                "re-encoded"
            } else {
                "copied"
            };
            format!("#{} {what}", stream.0)
        })
        .collect::<Vec<_>>()
        .join(", ");
    match edits.output {
        media::TrackOutput::Merged if tracks.is_empty() => "merged into one track".into(),
        media::TrackOutput::Merged => format!("merged into one track; {tracks}"),
        media::TrackOutput::Separate => tracks,
    }
}

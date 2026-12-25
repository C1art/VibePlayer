//! Saving the editor's work for the file and picking it up again next time.

use ::export::{LoudnessChange, PieceLayout};
use cut::{Part, Pieces, StreamIndex, Ticks};
use library::{CutSession, PieceSession, TrackSession};
use media::{AudioEdits, Decibels, Equalizer, Rotation, Sound, Speed, TrackEdit, TrackKeep};

use super::state::EditState;
use super::{Editor, PieceEdits};

impl Editor {
    /// Takes up the work saved in `session`, kept to what fits this file.
    pub(super) fn restore(&mut self, session: &CutSession) {
        let turn = Rotation::from_quarter_turns(session.turn);
        // Crops are of the turned picture, so its shape has to be known to fit them.
        self.state.turn = turn;
        let start = self
            .to_position(session.start)
            .clamp(Ticks::ZERO, self.duration);
        let end = self.to_position(session.end).clamp(start, self.duration);
        let streams: Vec<usize> = self.audio_streams.iter().map(|s| s.0).collect();
        let mut tracks = AudioEdits::default();
        for stream in session.removed_tracks(&streams) {
            let stream = StreamIndex(stream);
            if self.audio_streams.contains(&stream) {
                let removed = TrackEdit {
                    keep: TrackKeep::Remove,
                    ..TrackEdit::default()
                };
                tracks.set(stream, removed);
            }
        }
        if session.merge_audio {
            tracks.output = media::TrackOutput::Merged;
        }
        let parts = session
            .piece_sessions(&streams)
            .iter()
            .map(|piece| Part {
                kept: piece.kept,
                edits: self.piece_edits(piece),
            })
            .collect();
        let splits = session.splits.iter().map(|&s| self.to_position(s));
        self.state = EditState {
            start,
            end,
            pieces: Pieces::from_parts(splits.collect(), parts),
            layout: if session.separate_files {
                PieceLayout::Separate
            } else {
                PieceLayout::Joined
            },
            tracks,
            turn,
            audio_shift: Ticks(i64::from(session.audio_shift_ms) * 1_000),
            loudness: if session.normalize {
                LoudnessChange::Normalize
            } else {
                LoudnessChange::Keep
            },
        };
    }

    fn piece_edits(&self, piece: &PieceSession) -> PieceEdits {
        let mut audio = AudioEdits::default();
        for track in &piece.tracks {
            let stream = StreamIndex(track.stream);
            if self.audio_streams.contains(&stream) {
                audio.set(stream, track_edit(track));
            }
        }
        PieceEdits {
            crop: self.fitted_crop(piece.crop),
            speed: Speed::from_percent(piece.speed),
            audio,
        }
    }

    pub fn session(&self, now: u64) -> CutSession {
        let (splits, parts) = self.state.pieces.parts();
        let pieces = parts
            .iter()
            .map(|part| PieceSession {
                kept: part.kept,
                crop: part.edits.crop,
                speed: part.edits.speed.percent(),
                tracks: part
                    .edits
                    .audio
                    .iter()
                    .map(|(stream, edit)| track_session(stream, edit))
                    .collect(),
            })
            .collect();
        CutSession {
            path: self.source.clone(),
            timebase: self.timebase,
            start: self.to_stream(self.state.start),
            end: self.to_stream(self.state.end),
            gain: 0,
            equalizer: [0; 3],
            remove_audio: false,
            tracks: self
                .state
                .tracks
                .iter()
                .map(|(stream, edit)| track_session(stream, edit))
                .collect(),
            merge_audio: self.state.tracks.output == media::TrackOutput::Merged,
            splits: splits.iter().map(|&split| self.to_stream(split)).collect(),
            pieces,
            dropped: Vec::new(),
            first_dropped: false,
            separate_files: self.state.layout == PieceLayout::Separate,
            crop: None,
            speed: Speed::NORMAL.percent(),
            turn: self.state.turn.quarter_turns(),
            audio_shift_ms: i32::try_from(self.state.audio_shift.0 / 1_000).unwrap_or(0),
            normalize: self.state.loudness == LoudnessChange::Normalize,
            saved_at: now,
        }
    }
}

fn track_session(stream: StreamIndex, edit: TrackEdit) -> TrackSession {
    TrackSession {
        stream: stream.0,
        gain: edit.gain.0,
        equalizer: [
            edit.equalizer.bass.0,
            edit.equalizer.mid.0,
            edit.equalizer.treble.0,
        ],
        remove: edit.is_removed(),
        muted: edit.sound == Sound::Muted,
    }
}

fn track_edit(track: &TrackSession) -> TrackEdit {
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
        sound: if track.muted { Sound::Muted } else { Sound::On },
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use cut::Crop;
    use library::{EditorPreferences, SizeChoice};
    use playback::AudioSelection;

    use super::*;

    /// The editor on a 320×180 video.
    fn open(session: Option<&CutSession>, preferences: &EditorPreferences) -> Editor {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/h264_bframes.mp4");
        let info = media::probe(&fixture).unwrap();
        let context = eframe::egui::Context::default();
        Editor::new(&info, AudioSelection::All, session, preferences, &context).unwrap()
    }

    #[test]
    #[ignore]
    fn a_crop_of_a_turned_picture_comes_back_as_it_was() {
        let preferences = EditorPreferences::default();
        // Turned, the picture is 180×320.
        let crop = Crop {
            x: 0,
            y: 200,
            width: 160,
            height: 120,
        };
        let mut editor = open(None, &preferences);
        editor.rotate(true);
        editor.set_crop(Some(crop));
        let session = editor.session(0);
        assert_eq!(open(Some(&session), &preferences).crop(), Some(crop));
    }

    #[test]
    #[ignore]
    fn a_size_carried_over_from_a_bigger_video_does_not_re_encode_a_small_one() {
        let mut preferences = EditorPreferences::default();
        preferences.export.size = SizeChoice::Lines(180);
        assert!(!open(None, &preferences).reencodes_any_video());
        preferences.export.size = SizeChoice::Lines(120);
        assert!(open(None, &preferences).reencodes_any_video());
    }
}

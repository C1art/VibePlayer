use std::path::{Path, PathBuf};

use cut::{Crop, Ticks, Timebase};
use serde::{Deserialize, Serialize};

use crate::lenient::readable_entries;

pub(crate) const HISTORY_VERSION: u32 = 1;
const MAX_RECENTS: usize = 20;
const MAX_RESUME_ENTRIES: usize = 300;
const MAX_CUT_SESSIONS: usize = 100;
/// Files shorter than this start from the beginning every time.
const MIN_RESUMABLE_MICROS: i64 = 120_000_000;
/// Positions this close to either end aren't worth resuming.
const RESUME_MARGIN_MICROS: i64 = 15_000_000;

/// What the player remembers about files. New fields need `#[serde(default)]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub version: u32,
    #[serde(deserialize_with = "readable_entries")]
    pub recents: Vec<RecentFile>,
    #[serde(deserialize_with = "readable_entries")]
    pub resume: Vec<ResumeEntry>,
    #[serde(deserialize_with = "readable_entries")]
    pub cut_sessions: Vec<CutSession>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentFile {
    pub path: PathBuf,
    /// Unix seconds.
    pub opened_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumeEntry {
    pub path: PathBuf,
    /// Microseconds.
    pub position: Ticks,
    pub saved_at: u64,
}

/// The editor state for one file, so reopening it restores the trim.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CutSession {
    pub path: PathBuf,
    pub timebase: Timebase,
    pub start: Ticks,
    pub end: Ticks,
    /// One edit for every audio track, from before tracks were edited separately; read
    /// through [`CutSession::track_edits`].
    #[serde(default)]
    pub gain: i16,
    #[serde(default)]
    pub equalizer: [i16; 3],
    #[serde(default)]
    pub remove_audio: bool,
    /// The edited audio tracks; tracks not listed are left as they are. Since pieces have
    /// edits of their own, only removal is kept here.
    #[serde(default)]
    pub tracks: Vec<TrackSession>,
    /// The kept audio tracks are mixed into one on export.
    #[serde(default)]
    pub merge_audio: bool,
    /// Splits inside the clip, in the stream's ticks.
    #[serde(default)]
    pub splits: Vec<Ticks>,
    /// Each piece in order, one more than the splits; read through
    /// [`CutSession::piece_sessions`], which fills it in for older sessions.
    #[serde(default)]
    pub pieces: Vec<PieceSession>,
    /// From before pieces had their own edits: the splits whose following piece is dropped.
    #[serde(default)]
    pub dropped: Vec<Ticks>,
    /// From before pieces had their own edits: the piece before the first split is dropped.
    #[serde(default)]
    pub first_dropped: bool,
    /// Kept pieces export as separate files instead of one.
    #[serde(default)]
    pub separate_files: bool,
    /// From before pieces had their own edits: the whole clip's crop.
    #[serde(default)]
    pub crop: Option<Crop>,
    /// From before pieces had their own edits: the whole clip's speed, in percent.
    #[serde(default = "normal_speed")]
    pub speed: u16,
    /// Clockwise quarter turns on top of the video's own.
    #[serde(default)]
    pub turn: u8,
    /// Milliseconds the audio is moved later (earlier when negative) against the picture.
    #[serde(default)]
    pub audio_shift_ms: i32,
    /// Every audio track brought to a common loudness.
    #[serde(default)]
    pub normalize: bool,
    pub saved_at: u64,
}

fn normal_speed() -> u16 {
    100
}

fn kept() -> bool {
    true
}

/// One piece of the clip: whether it is kept, and its edits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceSession {
    #[serde(default = "kept")]
    pub kept: bool,
    #[serde(default)]
    pub crop: Option<Crop>,
    /// Percent of normal speed.
    #[serde(default = "normal_speed")]
    pub speed: u16,
    /// Gain and EQ of the tracks changed in this piece.
    #[serde(default)]
    pub tracks: Vec<TrackSession>,
}

/// The edit to one audio track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackSession {
    pub stream: usize,
    /// Tenths of a decibel.
    #[serde(default)]
    pub gain: i16,
    /// Bass, mid and treble, in tenths of a decibel.
    #[serde(default)]
    pub equalizer: [i16; 3],
    #[serde(default)]
    pub remove: bool,
    #[serde(default)]
    pub muted: bool,
}

impl CutSession {
    /// Each piece's state; a session from before pieces had their own edits gives its one
    /// crop, speed and audio levels to every piece.
    pub fn piece_sessions(&self, audio_streams: &[usize]) -> Vec<PieceSession> {
        if self.pieces.len() == self.splits.len() + 1 {
            return self.pieces.clone();
        }
        let levels: Vec<TrackSession> = self
            .track_edits(audio_streams)
            .into_iter()
            .filter(|track| track.gain != 0 || track.equalizer != [0; 3])
            .map(|track| TrackSession {
                remove: false,
                ..track
            })
            .collect();
        let first = std::iter::once(!self.first_dropped);
        let after = self
            .splits
            .iter()
            .map(|split| !self.dropped.contains(split));
        first
            .chain(after)
            .map(|kept| PieceSession {
                kept,
                crop: self.crop,
                speed: self.speed,
                tracks: levels.clone(),
            })
            .collect()
    }

    /// The audio tracks left out of the export.
    pub fn removed_tracks(&self, audio_streams: &[usize]) -> Vec<usize> {
        self.track_edits(audio_streams)
            .into_iter()
            .filter(|track| track.remove)
            .map(|track| track.stream)
            .collect()
    }

    /// The per-track edits; a session saved before tracks were edited separately gives its
    /// one edit to each of `audio_streams`.
    pub fn track_edits(&self, audio_streams: &[usize]) -> Vec<TrackSession> {
        let legacy = self.gain != 0 || self.equalizer != [0; 3] || self.remove_audio;
        if !self.tracks.is_empty() || !legacy {
            return self.tracks.clone();
        }
        audio_streams
            .iter()
            .map(|&stream| TrackSession {
                stream,
                gain: self.gain,
                equalizer: self.equalizer,
                remove: self.remove_audio,
                muted: false,
            })
            .collect()
    }
}

/// JSON holds only valid Unicode; one path that isn't would keep the whole history from saving.
fn can_be_saved(path: &Path) -> bool {
    path.to_str().is_some()
}

impl Default for History {
    fn default() -> History {
        History {
            version: HISTORY_VERSION,
            recents: Vec::new(),
            resume: Vec::new(),
            cut_sessions: Vec::new(),
        }
    }
}

impl History {
    pub fn add_recent(&mut self, path: &Path, now: u64) {
        if !can_be_saved(path) {
            return;
        }
        self.recents.retain(|recent| recent.path != path);
        self.recents.insert(
            0,
            RecentFile {
                path: path.to_path_buf(),
                opened_at: now,
            },
        );
        self.recents.truncate(MAX_RECENTS);
    }

    /// Forgets which files were opened and where they were left off; saved cuts stay.
    pub fn clear_watch_history(&mut self) {
        self.recents.clear();
        self.resume.clear();
    }

    pub fn resume_position(&self, path: &Path) -> Option<Ticks> {
        self.resume
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| entry.position)
    }

    /// Remembers where playback stopped, or forgets it if the file was short or nearly done.
    pub fn record_position(
        &mut self,
        path: &Path,
        position: Ticks,
        duration: Option<Ticks>,
        now: u64,
    ) {
        self.resume.retain(|entry| entry.path != path);
        let Some(duration) = duration else {
            return;
        };
        let resumable = can_be_saved(path)
            && duration.0 >= MIN_RESUMABLE_MICROS
            && position.0 >= RESUME_MARGIN_MICROS
            && position.0 <= duration.0 - RESUME_MARGIN_MICROS;
        if !resumable {
            return;
        }
        self.resume.insert(
            0,
            ResumeEntry {
                path: path.to_path_buf(),
                position,
                saved_at: now,
            },
        );
        self.resume.truncate(MAX_RESUME_ENTRIES);
    }

    pub fn cut_session(&self, path: &Path) -> Option<&CutSession> {
        self.cut_sessions
            .iter()
            .find(|session| session.path == path)
    }

    pub fn save_cut_session(&mut self, session: CutSession) {
        if !can_be_saved(&session.path) {
            return;
        }
        self.cut_sessions
            .retain(|existing| existing.path != session.path);
        self.cut_sessions.insert(0, session);
        self.cut_sessions.truncate(MAX_CUT_SESSIONS);
    }

    pub fn forget_cut_sessions(&mut self) {
        self.cut_sessions.clear();
    }

    /// Returns whether there was a session to forget.
    pub fn forget_cut_session(&mut self, path: &Path) -> bool {
        let before = self.cut_sessions.len();
        self.cut_sessions.retain(|session| session.path != path);
        self.cut_sessions.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Ticks = Ticks(3_600_000_000);

    #[test]
    fn a_session_from_before_per_track_edits_gives_its_edit_to_every_track() {
        let session: CutSession = serde_json::from_str(
            r#"{"path":"a.mkv","timebase":{"num":1,"den":1000},"start":0,"end":5,
                "gain":-60,"equalizer":[10,0,0],"remove_audio":false,"saved_at":0}"#,
        )
        .unwrap();
        let edits = session.track_edits(&[1, 2]);
        assert_eq!(edits.len(), 2);
        assert!(
            edits
                .iter()
                .all(|t| t.gain == -60 && t.equalizer == [10, 0, 0])
        );
        assert_eq!(edits[1].stream, 2);
        assert_eq!(session.speed, 100);
    }

    #[test]
    fn a_session_from_before_pieces_had_edits_gives_its_edits_to_every_piece() {
        let session: CutSession = serde_json::from_str(
            r#"{"path":"a.mkv","timebase":{"num":1,"den":1000},"start":0,"end":9,
                "tracks":[{"stream":1,"gain":-60,"remove":false},{"stream":2,"remove":true}],
                "splits":[3,6],"dropped":[3],"speed":150,"saved_at":0}"#,
        )
        .unwrap();
        let pieces = session.piece_sessions(&[1, 2]);
        let kept: Vec<bool> = pieces.iter().map(|piece| piece.kept).collect();
        assert_eq!(kept, [true, false, true]);
        assert!(pieces.iter().all(|piece| piece.speed == 150));
        assert!(pieces.iter().all(|piece| piece.tracks.len() == 1));
        assert_eq!(session.removed_tracks(&[1, 2]), [2]);
    }

    #[test]
    fn recents_move_to_front_without_duplicates() {
        let mut history = History::default();
        history.add_recent(Path::new("a.mp4"), 1);
        history.add_recent(Path::new("b.mp4"), 2);
        history.add_recent(Path::new("a.mp4"), 3);
        let paths: Vec<_> = history.recents.iter().map(|r| r.path.clone()).collect();
        assert_eq!(paths, [PathBuf::from("a.mp4"), PathBuf::from("b.mp4")]);
    }

    #[test]
    fn positions_near_the_ends_or_in_short_files_are_not_resumed() {
        let mut history = History::default();
        let path = Path::new("movie.mkv");
        history.record_position(path, Ticks(5_000_000), Some(HOUR), 1);
        assert_eq!(history.resume_position(path), None);
        history.record_position(path, HOUR - Ticks(1_000_000), Some(HOUR), 1);
        assert_eq!(history.resume_position(path), None);
        history.record_position(path, Ticks(30_000_000), Some(Ticks(60_000_000)), 1);
        assert_eq!(history.resume_position(path), None);
        history.record_position(path, Ticks(600_000_000), Some(HOUR), 1);
        assert_eq!(history.resume_position(path), Some(Ticks(600_000_000)));
    }

    #[test]
    fn finishing_a_file_forgets_its_resume_position() {
        let mut history = History::default();
        let path = Path::new("movie.mkv");
        history.record_position(path, Ticks(600_000_000), Some(HOUR), 1);
        history.record_position(path, HOUR, Some(HOUR), 2);
        assert_eq!(history.resume_position(path), None);
    }
}

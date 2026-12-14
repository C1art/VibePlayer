//! The clip editor: trim and split into pieces, crop, speed, and per-track audio.

mod audio_card;
mod audio_edits;
mod crop_overlay;
mod edits;
mod export;
mod keyframes;
mod panel;
mod preview;
mod state;
mod status;
mod timeline;
mod tool_cards;
mod trim_card;
mod waveform;

use std::path::PathBuf;

use ::export::{ExportJob, ExportResult, PieceLayout};
use cut::{Aspect, Part, Pieces, StreamIndex, Ticks, Timebase, TrimRequest, VideoQuality};
use eframe::egui;
use library::{CutSession, EditorPreferences, PieceSession, TrackSession};
use media::{AudioEdits, MediaInfo, Rotation, Speed, StreamKind, TrackEdit, TrackKeep};
use playback::AudioSelection;

use crate::os::PendingDialog;

pub use crop_overlay::show as show_crop;
pub use panel::{EditorAction, height, show as show_panel};

use audio_edits::track_edit;
use keyframes::{KeyframeFinder, KeyframeIndex};
use state::{EditState, UndoHistory};
use waveform::Waveform;

pub use state::PieceEdits;

/// The editor's tools, one tab each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Trim,
    Crop,
    Speed,
    Audio,
}

/// Editor state for the open file. Positions are microseconds from the start of the file,
/// like the player's; cut points are converted to the primary stream's ticks for export.
pub struct Editor {
    source: PathBuf,
    stream: StreamIndex,
    timebase: Timebase,
    origin: Ticks,
    duration: Ticks,
    /// The in and out points, the pieces and their edits, and the tracks kept.
    state: EditState,
    history: UndoHistory,
    /// The playhead: the piece under it is the one the tools edit.
    focus: Ticks,
    /// The split last clicked, which Delete removes.
    selected_split: Option<Ticks>,
    /// The speed and audio the player was last given for the piece under the playhead.
    previewed: Option<(Speed, AudioEdits)>,
    pub aspect: Aspect,
    /// The upright picture's size in pixels; `None` without video.
    frame_size: Option<(u32, u32)>,
    crop_drag: Option<crop_overlay::Drag>,
    pub quality: VideoQuality,
    pub tool: Tool,
    /// The player's speed when the editor opened, given back when it closes.
    pub player_speed: Speed,
    audio_streams: Vec<StreamIndex>,
    /// Tracks the export always rewrites, losslessly (a raw FLAC file's).
    lossless_rewrites: Vec<StreamIndex>,
    /// What to call each track in `audio_streams`: a short name and a full description.
    audio_labels: Vec<(String, String)>,
    /// The track being heard and edited, or all of them at once.
    audio_view: AudioSelection,
    keyframes: KeyframeFinder,
    index: KeyframeIndex,
    /// The file has no video: the cut is on its audio, frame by frame.
    audio_only: bool,
    waveform: Option<Waveform>,
    /// Waits for the keyframe scan to be done with the disk.
    waveform_pending: bool,
    /// The waveform of the tracks in view, redone when they or their edits change.
    waveform_view: Vec<f32>,
    waveform_view_stale: bool,
    repaint: egui::Context,
    pub snap_to_keyframes: bool,
    /// The split shortcut as written in tooltips.
    pub split_shortcut: String,
    /// Playing the selection, which stops at the end point.
    pub previewing: bool,
    pub smart_cut: bool,
    /// Why smart cut can't be used for this file, if it can't.
    pub smart_cut_unavailable: Option<String>,
    export: Option<ExportJob>,
    pub result: Option<Result<ExportResult, String>>,
    save_dialog: Option<PendingDialog>,
}

impl Editor {
    /// `None` for files without a video or audio stream to cut on. `audio_view` is what the
    /// player is playing: every track, or one.
    pub fn new(
        info: &MediaInfo,
        audio_view: AudioSelection,
        session: Option<&CutSession>,
        preferences: &EditorPreferences,
        repaint: &egui::Context,
    ) -> Option<Editor> {
        let primary = info
            .video()
            .map(|(stream, _)| stream)
            .or_else(|| info.streams_of(StreamKind::Audio).next())?;
        let timebase = primary.timebase?;
        let audio_only = info.video().is_none();
        let frame_size = info.video().map(|(_, video)| match video.rotation {
            Rotation::Clockwise90 | Rotation::Clockwise270 => (video.height, video.width),
            Rotation::None | Rotation::Half => (video.width, video.height),
        });
        let duration = info.duration?;
        let mut editor = Editor {
            source: info.path.clone(),
            stream: primary.index,
            timebase,
            origin: info.start_time,
            duration,
            state: EditState::whole(duration),
            history: UndoHistory::new(&EditState::whole(duration)),
            focus: Ticks::ZERO,
            selected_split: None,
            previewed: None,
            aspect: Aspect::Free,
            frame_size,
            crop_drag: None,
            quality: preferences.video_quality,
            tool: Tool::Trim,
            player_speed: Speed::NORMAL,
            audio_streams: info
                .streams_of(StreamKind::Audio)
                .map(|stream| stream.index)
                .collect(),
            lossless_rewrites: info
                .streams_of(StreamKind::Audio)
                .filter(|stream| ::export::rewritten_losslessly(info, stream))
                .map(|stream| stream.index)
                .collect(),
            audio_labels: info
                .streams_of(StreamKind::Audio)
                .map(|stream| {
                    let short = match &stream.language {
                        Some(language) => {
                            format!("#{} · {}", stream.index.0, language.to_uppercase())
                        }
                        None => format!("Track #{}", stream.index.0),
                    };
                    (short, crate::controls::track_label(stream))
                })
                .collect(),
            audio_view,
            keyframes: KeyframeFinder::new(info.path.clone(), primary.index, repaint.clone()),
            // Audio has no keyframes worth showing: every frame is one.
            index: if audio_only {
                KeyframeIndex::none()
            } else {
                KeyframeIndex::new(info.path.clone(), primary.index, repaint.clone())
            },
            audio_only,
            waveform: None,
            waveform_pending: true,
            waveform_view: Vec::new(),
            waveform_view_stale: true,
            repaint: repaint.clone(),
            snap_to_keyframes: preferences.snap_to_keyframes,
            split_shortcut: crate::shortcuts::label(&preferences.split_key),
            previewing: false,
            smart_cut: preferences.smart_cut,
            smart_cut_unavailable: ::export::smart_cut_support(info, primary.index).err(),
            export: None,
            result: None,
            save_dialog: None,
        };
        if let Some(session) = session.filter(|s| s.timebase == timebase) {
            editor.state = editor.restored(session);
            editor.history = UndoHistory::new(&editor.state);
        }
        Some(editor)
    }

    /// The state saved in `session`, kept to what fits this file.
    fn restored(&self, session: &CutSession) -> EditState {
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
        EditState {
            start,
            end,
            pieces: Pieces::from_parts(splits.collect(), parts),
            layout: if session.separate_files {
                PieceLayout::Separate
            } else {
                PieceLayout::Joined
            },
            tracks,
        }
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

    pub fn is_audio_only(&self) -> bool {
        self.audio_only
    }

    pub fn duration(&self) -> Ticks {
        self.duration
    }

    fn to_stream(&self, position: Ticks) -> Ticks {
        (position + self.origin).rescale(Timebase::MICROS, self.timebase)
    }

    fn to_position(&self, ticks: Ticks) -> Ticks {
        ticks.rescale(self.timebase, Timebase::MICROS) - self.origin
    }

    /// Takes on switches changed in the settings while the editor is open.
    pub fn load_preferences(&mut self, preferences: &EditorPreferences) {
        if self.smart_cut != preferences.smart_cut {
            self.result = None;
        }
        self.snap_to_keyframes = preferences.snap_to_keyframes;
        self.split_shortcut = crate::shortcuts::label(&preferences.split_key);
        self.smart_cut = preferences.smart_cut;
        self.quality = preferences.video_quality;
    }

    /// Carries the editor's switches over to the saved preferences, leaving the rest alone.
    pub fn store_preferences(&self, preferences: &mut EditorPreferences) {
        preferences.snap_to_keyframes = self.snap_to_keyframes;
        preferences.smart_cut = self.smart_cut;
        preferences.video_quality = self.quality;
    }

    /// Whether the export will re-encode the head of the cut.
    pub fn uses_smart_cut(&self) -> bool {
        self.smart_cut && self.smart_cut_unavailable.is_none()
    }

    /// Keyframe positions found so far, in player microseconds.
    pub fn keyframe_positions(&self) -> impl Iterator<Item = Ticks> + '_ {
        self.index.keyframes().iter().map(|&k| self.to_position(k))
    }

    /// Peak loudness per equal slice of the file, while it's being computed too.
    pub fn waveform_complete(&self) -> bool {
        !self.waveform_pending && self.waveform.as_ref().is_none_or(Waveform::is_complete)
    }

    /// Moves the start, snapping to the nearest keyframe when snapping is on.
    pub fn set_start(&mut self, position: Ticks) {
        let position = if self.snap_to_keyframes {
            let target = self.to_stream(position);
            let end = self.to_stream(self.state.end);
            keyframes::snap_start(self.index.keyframes(), target, end)
                .map_or(position, |k| self.to_position(k))
        } else {
            position
        };
        self.state.start = position.clamp(Ticks::ZERO, self.duration);
        if self.state.end <= self.state.start {
            self.state.end = self.duration;
        }
        self.result = None;
    }

    /// Moves the start to the previous or next keyframe. Returns the new start if it moved.
    pub fn step_start_to_keyframe(&mut self, forward: bool) -> Option<Ticks> {
        let current = self.to_stream(self.state.start);
        let keyframes = self.index.keyframes();
        let target = if forward {
            keyframes::next(keyframes, current)
        } else {
            keyframes::previous(keyframes, current)
        }?;
        let position = self.to_position(target).clamp(Ticks::ZERO, self.duration);
        if position >= self.state.end {
            return None;
        }
        self.state.start = position;
        self.result = None;
        Some(position)
    }

    pub fn set_end(&mut self, position: Ticks) {
        self.state.end = position.clamp(Ticks::ZERO, self.duration);
        if self.state.end <= self.state.start {
            self.state.start = Ticks::ZERO;
        }
        self.result = None;
    }

    fn request(&self, start: Ticks, end: Ticks) -> TrimRequest {
        TrimRequest {
            stream: self.stream,
            timebase: self.timebase,
            start: self.to_stream(start),
            end: self.to_stream(end),
        }
    }

    pub fn source(&self) -> &std::path::Path {
        &self.source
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
            saved_at: now,
        }
    }

    /// Advances the save dialog and the running export. Returns whether anything changed.
    pub fn poll(&mut self) -> bool {
        // A change settles into an undo step once no drag is making it.
        let busy = self.repaint.input(|input| input.pointer.any_down());
        self.history.observe(&self.state, busy);
        let mut changed = self.index.poll();
        // One scan at a time: on a hard disk two would make each other seek.
        if self.index.is_complete() && self.waveform_pending {
            self.waveform_pending = false;
            self.waveform = Some(Waveform::new(
                self.source.clone(),
                self.audio_streams.clone(),
                self.duration,
                self.repaint.clone(),
            ));
        }
        if let Some(waveform) = &mut self.waveform {
            self.waveform_view_stale |= waveform.poll();
        }
        if self.waveform_view_stale {
            self.refresh_waveform_view();
            changed = true;
        }
        changed |= self.poll_export();
        changed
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
    }
}

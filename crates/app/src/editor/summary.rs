//! What the export will do, said plainly: whether the video and audio are copied or
//! re-encoded and why, and where the cuts land.

use cut::Ticks;
use eframe::egui;
use library::{AudioFormatChoice, OutputChoice};
use media::Speed;

use super::Editor;
use super::export::{CutView, PlanError, Plans};
use super::panel::{clock, seconds};
use crate::theme;

/// One sentence and its color.
pub(super) struct Status {
    pub text: String,
    pub color: egui::Color32,
}

impl Status {
    fn new(text: impl Into<String>, color: egui::Color32) -> Status {
        Status {
            text: text.into(),
            color,
        }
    }
}

pub(super) struct Summary {
    /// `None` when the export has no video.
    pub video: Option<Status>,
    /// `None` when the export has no audio.
    pub audio: Option<Status>,
    pub cuts: Status,
    /// A word for the whole export, and its color.
    pub badge: (&'static str, egui::Color32),
}

pub(super) fn summary(editor: &Editor, plans: Option<&Plans>, cuts: &[CutView]) -> Summary {
    let video = video(editor);
    let audio = audio(editor);
    let video_reencoded = editor.reencodes_any_video();
    let audio_reencoded = audio
        .as_ref()
        .is_some_and(|line| line.color == theme::smart());
    let badge = if video_reencoded || (video.is_none() && audio_reencoded) {
        ("Re-encode", theme::smart())
    } else if cuts.iter().any(|cut| cut.reencoded_until.is_some()) {
        ("Smart cut", theme::smart())
    } else {
        ("Lossless", style::SUCCESS)
    };
    Summary {
        video,
        audio,
        cuts: status(editor, plans, cuts, audio_reencoded),
        badge,
    }
}

/// Copied, tagged with the turn, or re-encoded and why.
fn video(editor: &Editor) -> Option<Status> {
    let choice = editor.output_choice();
    if editor.is_audio_only() || choice == OutputChoice::AudioOnly {
        return None;
    }
    if choice == OutputChoice::Gif {
        return Some(Status::new(
            format!(
                "Made into a GIF at {} fps, up to {} px, without sound.",
                editor.choices.gif_frame_rate, editor.choices.gif_size
            ),
            theme::smart(),
        ));
    }
    let mut reasons = Vec::new();
    if editor.any_kept(|edits| edits.crop.is_some()) {
        reasons.push("crop");
    }
    if editor.any_kept(|edits| edits.speed != Speed::NORMAL) {
        reasons.push("speed");
    }
    if editor.output_options().size != ::export::SizeLimit::Original {
        reasons.push("size");
    }
    if reasons.is_empty() && editor.redraws_gif() {
        let text = if editor.writes_gif() {
            "The GIF is redrawn: only its end can be cut without that."
        } else {
            "Video is re-encoded for the new format."
        };
        return Some(Status::new(text, theme::smart()));
    }
    if reasons.is_empty() {
        let text = if editor.turn() == media::Rotation::None {
            "Video is copied: no quality loss."
        } else {
            "Video is copied and tagged to play turned: no quality loss."
        };
        return Some(Status::new(text, style::SUCCESS));
    }
    Some(Status::new(
        format!("Video is re-encoded for the {}.", listed(&reasons)),
        theme::smart(),
    ))
}

/// Copied, removed, or re-encoded and why.
fn audio(editor: &Editor) -> Option<Status> {
    if editor.output_choice() == OutputChoice::Gif || editor.audio_streams().is_empty() {
        return None;
    }
    if editor.kept_tracks().is_empty() {
        return Some(Status::new("Audio is left out.", theme::keyframe()));
    }
    let mut reasons = Vec::new();
    if editor.any_kept(|edits| edits.speed != Speed::NORMAL) {
        reasons.push("speed");
    }
    if editor.any_kept(super::PieceEdits::changes_audio) {
        reasons.push("volume");
    }
    if editor.merges_tracks() {
        reasons.push("mix");
    }
    if editor.normalizes() {
        reasons.push("loudness");
    }
    if editor.output_options().audio_shift != Ticks::ZERO {
        reasons.push("delay");
    }
    if editor.joins_stretches() {
        reasons.push("joins between pieces");
    }
    match editor.format_choice() {
        AudioFormatChoice::Same => {}
        AudioFormatChoice::Mp3 => reasons.push("conversion to MP3"),
        AudioFormatChoice::M4a => reasons.push("conversion to M4A"),
        AudioFormatChoice::Flac => reasons.push("conversion to FLAC"),
        AudioFormatChoice::Wav => reasons.push("conversion to WAV"),
    }
    if reasons.is_empty() && editor.rewrites_losslessly() {
        // A FLAC file's length lives in a header that copying can't fix.
        return Some(Status::new(
            "Audio is rewritten losslessly.",
            style::SUCCESS,
        ));
    }
    if reasons.is_empty() {
        return Some(Status::new(
            "Audio is copied: no quality loss.",
            style::SUCCESS,
        ));
    }
    Some(Status::new(
        format!("Audio is re-encoded for the {}.", listed(&reasons)),
        theme::smart(),
    ))
}

/// "a", "a and b", "a, b and c".
fn listed(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Where the cuts land.
fn status(
    editor: &Editor,
    plans: Option<&Plans>,
    cuts: &[CutView],
    audio_reencoded: bool,
) -> Status {
    let on_audio = editor.cuts_on_audio();
    match plans {
        None if on_audio => Status::new("Reading the audio around the cuts…", style::TEXT_DIM),
        None => Status::new("Finding the keyframes around the cuts…", style::TEXT_DIM),
        Some(Err(PlanError::NothingKept)) => Status::new(
            "Every piece is dropped: keep at least one to export.",
            style::DANGER,
        ),
        Some(Err(error)) => Status::new(format!("Can't cut here: {error}."), style::DANGER),
        Some(Ok(_)) if editor.reencodes_any_video() => {
            Status::new("Every cut lands exactly where you put it.", style::SUCCESS)
        }
        Some(Ok(_)) => match cuts {
            [cut] if on_audio => audio_cut(cut, audio_reencoded),
            [cut] => video_cut(cut),
            _ => pieces(cuts, on_audio),
        },
    }
}

/// A file without video starts on a whole audio frame.
fn audio_cut(cut: &CutView, reencoded: bool) -> Status {
    let shift = seconds(cut.requested - cut.start);
    if shift > 0.0005 {
        let why = if reencoded {
            ""
        } else {
            ", so nothing is re-encoded"
        };
        Status::new(
            format!("Starts on the audio frame {shift:.3} s before your start{why}."),
            theme::keyframe(),
        )
    } else if shift < -0.0005 {
        Status::new(
            format!(
                "Starts on the first audio frame, {:.3} s after your start.",
                -shift
            ),
            theme::keyframe(),
        )
    } else {
        Status::new("Starts exactly at your start.", style::SUCCESS)
    }
}

fn video_cut(cut: &CutView) -> Status {
    if let Some(until) = cut.reencoded_until {
        let span = seconds(until - cut.start);
        let text = if until >= cut.end {
            format!(
                "Frame-accurate. The whole clip is re-encoded ({} frames, {span:.2} s) because \
                 it ends before the next keyframe.",
                cut.reencoded_frames
            )
        } else {
            format!(
                "Frame-accurate. Re-encodes {} frames ({span:.2} s) up to the keyframe at {}; \
                 the rest is copied.",
                cut.reencoded_frames,
                clock(until)
            )
        };
        return Status::new(text, theme::smart());
    }
    let shift = cut.requested - cut.start;
    if shift < Ticks::ZERO {
        Status::new(
            format!(
                "Starts at the first keyframe at {}, {:.3} s after your start: nothing before \
                 it can be decoded.",
                clock(cut.start),
                -seconds(shift)
            ),
            theme::keyframe(),
        )
    } else if shift > Ticks::ZERO {
        Status::new(
            format!(
                "Starts at the keyframe at {}, {:.3} s before your start, so nothing is \
                 re-encoded.",
                clock(cut.start),
                seconds(shift)
            ),
            theme::keyframe(),
        )
    } else {
        Status::new("Starts exactly on a keyframe.", style::SUCCESS)
    }
}

/// Several kept stretches, each starting on its own keyframe or smart-cut head.
fn pieces(cuts: &[CutView], on_audio: bool) -> Status {
    let count = cuts.len();
    let frames: u32 = cuts.iter().map(|cut| cut.reencoded_frames).sum();
    if frames > 0 {
        return Status::new(
            format!(
                "Frame-accurate. Re-encodes {frames} frames at the starts of the {count} \
                 pieces; the rest is copied."
            ),
            theme::smart(),
        );
    }
    let moved = cuts.iter().filter(|cut| cut.start != cut.requested).count();
    let unit = if on_audio {
        "an audio frame"
    } else {
        "a keyframe"
    };
    match moved {
        0 if on_audio => Status::new(
            format!("{count} pieces, each starting exactly at its cut."),
            style::SUCCESS,
        ),
        0 => Status::new(
            format!("{count} pieces, each starting on a keyframe."),
            style::SUCCESS,
        ),
        _ => Status::new(
            format!(
                "{moved} of {count} pieces start on {unit} next to your cut, as the timeline marks, \
                 so nothing is re-encoded."
            ),
            theme::keyframe(),
        ),
    }
}

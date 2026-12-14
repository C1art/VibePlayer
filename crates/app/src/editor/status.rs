//! The editor's status line: what the export will do, in one sentence.

use ::export::PieceLayout;
use cut::Ticks;
use eframe::egui;

use super::Editor;
use super::export::{CutView, PlanError, Plans};
use super::panel::{clock, seconds};
use crate::theme;

/// What the plan means for the user, in one line and a color.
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

pub(super) fn status(editor: &Editor, plans: Option<&Plans>, cuts: &[CutView]) -> Status {
    let mut status = match plans {
        None if editor.is_audio_only() => {
            Status::new("Reading the audio around the cuts…", theme::TEXT_DIM)
        }
        None => Status::new("Finding the keyframes around the cuts…", theme::TEXT_DIM),
        Some(Err(PlanError::NothingKept)) => Status::new(
            "Every piece is dropped: keep at least one to export.",
            theme::DANGER,
        ),
        Some(Err(error)) => Status::new(format!("Can't cut here: {error}."), theme::DANGER),
        Some(Ok(_)) if editor.reencodes() => reencode(editor),
        Some(Ok(_)) => match cuts {
            [cut] if editor.is_audio_only() => audio_cut(cut),
            [cut] => video_cut(cut),
            _ => pieces(editor, cuts),
        },
    };
    let joined = cuts.len() > 1 && editor.piece_layout() == PieceLayout::Joined;
    if joined && plans.is_some_and(Result::is_ok) && !editor.reencodes() {
        status
            .text
            .push_str(" Audio is re-encoded to join the pieces.");
    }
    status
}

/// Why the whole video (or, without one, the audio) is re-encoded.
fn reencode(editor: &Editor) -> Status {
    let cropped = editor.any_kept(|edits| edits.crop.is_some());
    let sped = editor.any_kept(|edits| edits.speed != media::Speed::NORMAL);
    let reason = match (cropped, sped) {
        (true, true) => "crop and speed change",
        (true, false) => "crop",
        (false, _) => "speed change",
    };
    let text = if editor.is_audio_only() {
        format!("Re-encodes the audio for the {reason}.")
    } else {
        format!("Re-encodes the video for the {reason}; every cut is exact.")
    };
    Status::new(text, theme::smart())
}

/// A file without video starts on a whole audio frame.
fn audio_cut(cut: &CutView) -> Status {
    let shift = seconds(cut.requested - cut.start);
    if shift > 0.0005 {
        Status::new(
            format!(
                "Starts on the audio frame {shift:.3} s before your start, so nothing is re-encoded."
            ),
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
        Status::new("Starts exactly at your start.", theme::SUCCESS)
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
        Status::new(
            "Starts exactly on a keyframe. Video is copied untouched.",
            theme::SUCCESS,
        )
    }
}

/// Several kept stretches, each starting on its own keyframe or smart-cut head.
fn pieces(editor: &Editor, cuts: &[CutView]) -> Status {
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
    let unit = if editor.is_audio_only() {
        "an audio frame"
    } else {
        "a keyframe"
    };
    match moved {
        0 if editor.is_audio_only() => Status::new(
            format!("{count} pieces, each starting exactly at its cut."),
            theme::SUCCESS,
        ),
        0 => Status::new(
            format!("{count} pieces, each starting on a keyframe. Video is copied untouched."),
            theme::SUCCESS,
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

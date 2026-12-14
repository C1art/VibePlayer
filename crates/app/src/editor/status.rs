//! The editor's status line: what the planned cut will do, in one sentence.

use cut::{Ticks, Timebase};
use eframe::egui;

use super::Editor;
use super::panel::{clock, seconds};
use crate::theme;

/// What the plan means for the user, in one line and a color.
pub(super) struct Status {
    pub text: String,
    pub color: egui::Color32,
}

/// What the cut means for a file without video: it starts on a whole audio frame.
fn audio_status(plan: Option<&Result<cut::CutPlan, cut::CutError>>) -> Status {
    match plan {
        None => Status {
            text: "Reading the audio around the start…".into(),
            color: theme::TEXT_DIM,
        },
        Some(Err(error)) => Status {
            text: format!("Can't cut here: {error}."),
            color: theme::DANGER,
        },
        Some(Ok(plan)) => {
            let shift = seconds(plan.start_shift().rescale(plan.timebase, Timebase::MICROS));
            if shift > 0.0005 {
                Status {
                    text: format!(
                        "Starts on the audio frame {shift:.3} s before your start, so nothing is re-encoded."
                    ),
                    color: theme::keyframe(),
                }
            } else if shift < -0.0005 {
                Status {
                    text: format!(
                        "Starts on the first audio frame, {:.3} s after your start.",
                        -shift
                    ),
                    color: theme::keyframe(),
                }
            } else {
                Status {
                    text: "Starts exactly at your start.".into(),
                    color: theme::SUCCESS,
                }
            }
        }
    }
}

pub(super) fn status(
    editor: &Editor,
    plan: Option<&Result<cut::CutPlan, cut::CutError>>,
    reencoded_until: Option<Ticks>,
) -> Status {
    if editor.is_audio_only() {
        return audio_status(plan);
    }
    match plan {
        None => Status {
            text: "Finding the keyframes around the start…".into(),
            color: theme::TEXT_DIM,
        },
        Some(Err(error)) => Status {
            text: format!("Can't cut here: {error}."),
            color: theme::DANGER,
        },
        Some(Ok(plan)) => match (plan.reencode, reencoded_until) {
            (Some(head), Some(until)) => {
                let span = seconds(until - editor.start);
                let text = if until >= editor.end {
                    format!(
                        "Frame-accurate. The whole clip is re-encoded ({} frames, {span:.2} s) because it ends before the next keyframe.",
                        head.frames
                    )
                } else {
                    format!(
                        "Frame-accurate. Re-encodes {} frames ({span:.2} s) up to the keyframe at {}; the rest is copied.",
                        head.frames,
                        clock(until)
                    )
                };
                Status {
                    text,
                    color: theme::smart(),
                }
            }
            _ if plan.start_shift() < Ticks::ZERO => Status {
                text: format!(
                    "Starts at the first keyframe at {}, {:.3} s after your start: nothing \
                     before it can be decoded.",
                    clock(editor.plan_start_position(plan)),
                    seconds(Ticks(-plan.start_shift().0).rescale(plan.timebase, Timebase::MICROS))
                ),
                color: theme::keyframe(),
            },
            _ if plan.start_shift() > Ticks::ZERO => {
                let shift = plan.start_shift().rescale(plan.timebase, Timebase::MICROS);
                Status {
                    text: format!(
                        "Starts at the keyframe at {}, {:.3} s before your start, so nothing is re-encoded.",
                        clock(editor.plan_start_position(plan)),
                        seconds(shift)
                    ),
                    color: theme::keyframe(),
                }
            }
            _ => Status {
                text: "Starts exactly on a keyframe. Video is copied untouched.".into(),
                color: theme::SUCCESS,
            },
        },
    }
}

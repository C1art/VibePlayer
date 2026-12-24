//! Dragging the playhead: seeks are thinned out, and playback waits until it is let go.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::actions::Action;
use crate::app::VibePlayerApp;
use crate::editor;

/// Keyframe seeks while dragging the seek bar are sent at most this often.
const SCRUB_INTERVAL: Duration = Duration::from_millis(60);

impl VibePlayerApp {
    /// Dragging the playhead pauses playback, which would otherwise keep moving the picture
    /// between the drag's seeks.
    pub(crate) fn hold_playback_while_scrubbing(&mut self, actions: &[Action]) {
        let Some(session) = &mut self.session else {
            return;
        };
        if actions.iter().any(is_scrub) && session.player.is_playing() {
            session.player.pause();
            self.resume_after_scrub = true;
        }
    }

    /// Plays on once the playhead is let go, after its final seek.
    pub(crate) fn resume_after_scrubbing(&mut self, ctx: &egui::Context, now: Instant) {
        if !self.resume_after_scrub || ctx.input(|input| input.pointer.any_down()) {
            return;
        }
        self.resume_after_scrub = false;
        if let Some(session) = &mut self.session {
            session.player.play(now);
        }
    }

    /// Lets through at most one scrub (keyframe seek) per interval. The latest one held back
    /// is sent once the interval is up, so the picture matches where the pointer stopped.
    pub(crate) fn handle_scrub_throttle(
        &mut self,
        ctx: &egui::Context,
        actions: &mut Vec<Action>,
        now: Instant,
    ) {
        let mut latest = None;
        actions.retain(|action| {
            let scrub = is_scrub(action);
            if scrub {
                latest = Some(action.clone());
            } else if moves_playhead(action) {
                // A committed seek supersedes a held-back scrub.
                self.pending_scrub = None;
            }
            !scrub
        });
        if latest.is_some() {
            self.pending_scrub = latest;
        }
        if self.pending_scrub.is_none() {
            return;
        }
        let wait = self.last_scrub.map_or(Duration::ZERO, |last| {
            SCRUB_INTERVAL.saturating_sub(now - last)
        });
        if wait.is_zero() {
            self.last_scrub = Some(now);
            actions.extend(self.pending_scrub.take());
        } else {
            ctx.request_repaint_after(wait);
        }
    }
}

fn is_scrub(action: &Action) -> bool {
    matches!(
        action,
        Action::SeekTo {
            mode: playback::SeekMode::Keyframe,
            ..
        } | Action::Editor(editor::EditorAction::Seek(_, playback::SeekMode::Keyframe))
    )
}

fn moves_playhead(action: &Action) -> bool {
    use editor::EditorAction;
    matches!(
        action,
        Action::SeekTo { .. }
            | Action::SeekBy { .. }
            | Action::NextChapter
            | Action::PreviousChapter
            | Action::StepBack
            | Action::StepForward
            | Action::Editor(
                EditorAction::Seek(..) | EditorAction::StepBack | EditorAction::StepForward
            )
    )
}

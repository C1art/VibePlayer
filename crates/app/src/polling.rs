//! What the workers and the system have finished since the last frame, and what the system is
//! told in return.

use std::time::{Duration, Instant};

use eframe::egui;
use library::log;
use playback::{LoadState, Player};

use crate::actions::Action;
use crate::app::{VibePlayerApp, unix_now};
use crate::editor::Editor;
use crate::os::{NowPlaying, StayAwake, TaskbarState};
use crate::{chapters, diagnostics, video_view};

/// How often the seek bar is redrawn for a long file with sound alone.
const AUDIO_REPAINT: Duration = Duration::from_millis(100);
/// Steps across the seek bar that look smooth: about one a pixel.
const SEEK_BAR_STEPS: u32 = 1500;

impl VibePlayerApp {
    pub(crate) fn poll_session(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        now: Instant,
    ) {
        let Some(session) = &mut self.session else {
            return;
        };
        if let Some(render_state) = frame.wgpu_render_state() {
            video_view::follow_display(render_state);
        }
        let update = session.player.update(now);
        session.log.observe(&session.player);
        if update.frame_changed
            && let (Some(render_state), Some(video)) =
                (frame.wgpu_render_state(), session.player.current_frame())
        {
            video_view::upload(render_state, video);
        }
        if session.poll_thumbnails() | session.poll_cover(ctx) {
            ctx.request_repaint();
        }
        match session.player.state() {
            LoadState::Failed(error) => {
                log::error(format!(
                    "couldn't open {}: {error}",
                    session.player.path().display()
                ));
                self.error = Some(format!("Couldn't open {}: {error}", session.file_name()));
                self.session = None;
                if let Some(render_state) = frame.wgpu_render_state() {
                    video_view::clear(render_state);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("VibePlayer".into()));
                return;
            }
            LoadState::Ready(opened) if !session.title_shown => {
                session.title_shown = true;
                log::info(format!("opened {}", diagnostics::describe(&opened.info)));
                session.chapters = chapters::marks(&opened.info).into();
                // Only files that actually opened belong in Recent.
                self.history.add_recent(session.player.path(), unix_now());
                if let Some(saver) = &self.saver {
                    saver.save_history(&self.history);
                }
                let title = format!("{} — VibePlayer", session.file_name());
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
            }
            _ => {}
        }
        if session.player.is_playing() || session.player.is_seeking() {
            match audio_repaint_interval(&session.player) {
                Some(interval) if self.editor.is_none() => ctx.request_repaint_after(interval),
                _ => ctx.request_repaint(),
            }
        } else if let Some(after) = update.repaint_after {
            ctx.request_repaint_after(after);
        }
    }

    /// Takes what the user chose in a file or folder dialog.
    pub(crate) fn poll_dialogs(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if let Some(dialog) = &self.open_dialog
            && let Some(choice) = dialog.poll()
        {
            self.open_dialog = None;
            if let Some(path) = choice {
                actions.push(Action::Open(path));
            }
        }
        if let Some((kind, dialog)) = &self.folder_dialog
            && let Some(choice) = dialog.poll()
        {
            let kind = *kind;
            self.folder_dialog = None;
            if let Some(folder) = choice {
                match kind {
                    crate::settings_window::FolderKind::Exports => {
                        self.settings.editor.export_folder = Some(folder);
                    }
                    crate::settings_window::FolderKind::Snapshots => {
                        self.settings.snapshot_folder = Some(folder);
                    }
                }
                self.save_settings();
            }
        }
        // A dialog's thread can't wake the window when it is done.
        let choosing_output = self.editor.as_ref().is_some_and(Editor::choosing_path);
        if self.open_dialog.is_some() || self.folder_dialog.is_some() || choosing_output {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Gives the renderer the editor's turn, and takes it back when the editor closes.
    pub(crate) fn follow_editor_turn(&mut self) {
        let turn = self
            .editor
            .as_ref()
            .map_or(media::Rotation::None, Editor::turn);
        if turn != self.applied_turn
            && let Some(render_state) = &self.render_state
        {
            video_view::set_turn(render_state, turn);
            self.applied_turn = turn;
        }
    }

    /// Tells the system what is playing: its media controls, the taskbar button, and whether
    /// the screen may switch off.
    pub(crate) fn update_media_controls(&mut self) {
        let now_playing = self.session.as_ref().and_then(|session| {
            session.player.opened()?;
            Some((session.file_name(), session.player.is_playing()))
        });
        self.media_controls
            .update(now_playing.as_ref().map(|(title, playing)| NowPlaying {
                title,
                playing: *playing,
            }));
        let export = self
            .editor
            .as_ref()
            .filter(|editor| editor.is_exporting())
            .map(Editor::export_fraction);
        self.taskbar.update(TaskbarState {
            playing: now_playing.map(|(_, playing)| playing),
            progress: export.or(self.updates.download_progress()),
        });
        let playing = self.session.as_ref().filter(|s| s.player.is_playing());
        let awake = match playing {
            Some(session) if session.player.has_video() => StayAwake::Display,
            None if export.is_none() => StayAwake::No,
            _ => StayAwake::System,
        };
        if awake != self.awake {
            self.awake = awake;
            crate::os::stay_awake(awake);
        }
    }
}

/// With no picture to keep up with, only the seek bar moves: redrawing once a pixel is enough.
fn audio_repaint_interval(player: &Player) -> Option<Duration> {
    if player.has_video() || player.is_seeking() {
        return None;
    }
    let length = player.speed().media_to_wall(player.duration()?);
    let step = Duration::from_micros(u64::try_from(length.0).ok()?) / SEEK_BAR_STEPS;
    Some(step.min(AUDIO_REPAINT))
}

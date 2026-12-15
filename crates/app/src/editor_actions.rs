use std::time::Instant;

use cut::Ticks;
use eframe::egui;
use playback::SeekMode;

use crate::app::{VibePlayerApp, unix_now};
use crate::editor::{Editor, EditorAction, PREVIEW_SLACK};
use crate::os;
use crate::snapshot::SnapshotRequest;

impl VibePlayerApp {
    /// Says so and returns `true` while an export runs, which closing the editor would cancel.
    pub(crate) fn export_in_the_way(&mut self) -> bool {
        let exporting = self.editor.as_ref().is_some_and(Editor::is_exporting);
        if exporting {
            self.osd.show("Finish or cancel the export first");
        }
        exporting
    }

    pub(crate) fn toggle_editor(&mut self, ctx: &egui::Context) {
        if self.editor.is_some() {
            if !self.export_in_the_way() {
                self.close_editor();
            }
            return;
        }
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(opened) = session.player.opened() else {
            return;
        };
        let saved = self.history.cut_session(&opened.info.path);
        // The editor starts on what is being heard: every track, or the one picked.
        let heard = opened.audio.unwrap_or(playback::AudioSelection::All);
        match Editor::new(&opened.info, heard, saved, &self.settings.editor, ctx) {
            Some(mut editor) => {
                // The preview plays at the export's speed, given back on closing.
                editor.player_speed = session.player.speed();
                editor.preview_audio(&mut session.player);
                editor.follow_player(&mut session.player);
                self.editor = Some(editor);
                self.info_open = false;
            }
            None => self.osd.show("This file can't be trimmed"),
        }
    }

    /// Leaves the editor, remembering its trim and dropping its audio preview.
    pub(crate) fn close_editor(&mut self) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        if editor.is_edited() {
            self.history.save_cut_session(editor.session(unix_now()));
            self.save_history();
        } else if self.history.forget_cut_session(editor.source()) {
            // Reset to the whole file: an older trim must not come back next time.
            self.save_history();
        }
        if let Some(session) = &mut self.session {
            session.player.set_audio_edits(media::AudioEdits::default());
            session.player.set_speed(editor.player_speed);
        }
    }

    /// The time of the frame on screen, where a cut at the playhead goes.
    pub(crate) fn playhead(&self) -> Option<Ticks> {
        let player = &self.session.as_ref()?.player;
        Some(
            player
                .current_frame()
                .map_or(player.position(), |frame| frame.pts),
        )
    }

    pub(crate) fn split_here(&mut self) {
        let Some(position) = self.playhead() else {
            return;
        };
        let Some(editor) = &mut self.editor else {
            return;
        };
        if let Some(split) = editor.split_at(position) {
            self.osd.show("Split");
            if split != position
                && let Some(session) = &mut self.session
            {
                session.player.seek(split, SeekMode::Exact);
            }
        } else {
            self.osd.show("Move inside the clip to split it");
        }
    }

    pub(crate) fn remove_selected_split(&mut self) {
        if let Some(editor) = &mut self.editor
            && editor.remove_selected_split()
        {
            self.osd.show("Split removed");
        }
    }

    /// Undoes the last change, or redoes the last undone one.
    pub(crate) fn step_history(&mut self, forward: bool) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let message = match (
            forward,
            forward && editor.redo() || !forward && editor.undo(),
        ) {
            (false, true) => "Undone",
            (true, true) => "Redone",
            (false, false) => "Nothing to undo",
            (true, false) => "Nothing to redo",
        };
        self.osd.show(message);
    }

    pub(crate) fn toggle_piece_here(&mut self) {
        let Some(position) = self.playhead() else {
            return;
        };
        let Some(editor) = &mut self.editor else {
            return;
        };
        if editor.pieces().len() < 2 {
            self.osd.show("Split the clip first");
        } else if editor.toggle_piece(position) {
            self.osd.show("Piece kept");
        } else {
            self.osd.show("Piece dropped");
        }
    }

    pub(crate) fn set_trim_point(&mut self, start: bool) {
        let Some(position) = self.playhead() else {
            return;
        };
        let Some(editor) = &mut self.editor else {
            return;
        };
        if start {
            editor.set_start(position);
            self.osd.show("Start set");
        } else {
            editor.set_end(position);
            self.osd.show("End set");
        }
    }

    pub(crate) fn apply_editor(&mut self, action: EditorAction, now: Instant) {
        match action {
            EditorAction::Close => {
                if !self.export_in_the_way() {
                    self.close_editor();
                }
            }
            EditorAction::ToggleSettings => self.settings_open = !self.settings_open,
            EditorAction::OpenFile => {
                if self.open_dialog.is_none() {
                    self.open_dialog = os::open_file_dialog();
                    if self.open_dialog.is_none() {
                        self.osd.show("Drop a file onto the window to open it");
                    }
                }
            }
            EditorAction::Export => {
                if let Some(editor) = &mut self.editor {
                    editor.begin_export(self.settings.editor.export_folder.as_deref());
                }
            }
            EditorAction::PreferencesChanged => {
                if let Some(editor) = &self.editor {
                    editor.store_preferences(&mut self.settings.editor);
                    self.save_settings();
                }
            }
            EditorAction::StartToKeyframe { forward } => {
                let moved = self
                    .editor
                    .as_mut()
                    .and_then(|e| e.step_start_to_keyframe(forward));
                match (moved, &mut self.session) {
                    (Some(start), Some(session)) => session.player.seek(start, SeekMode::Exact),
                    _ => self.osd.show("No keyframe that way"),
                }
            }
            EditorAction::Cancel => {
                if let Some(editor) = &mut self.editor {
                    editor.cancel_export();
                }
            }
            EditorAction::Open(path) => {
                if !self.export_in_the_way() {
                    self.open(path, now);
                }
            }
            EditorAction::ShowInFolder(path) => os::show_in_folder(&path),
            EditorAction::Split => self.split_here(),
            EditorAction::SetPoint { start } => self.set_trim_point(start),
            EditorAction::Snapshot => self.take_snapshot(),
            EditorAction::TogglePlay => self.toggle_play_in_editor(now),
            EditorAction::TogglePreviewMode => self.toggle_preview_mode(),
            EditorAction::Undo => self.step_history(false),
            EditorAction::Redo => self.step_history(true),
            EditorAction::TogglePiece => self.toggle_piece_here(),
            other => {
                let (Some(session), Some(editor)) = (&mut self.session, &mut self.editor) else {
                    return;
                };
                let player = &mut session.player;
                match other {
                    EditorAction::Seek(position, mode) => player.seek(position, mode),
                    EditorAction::StepBack => player.step_backward(now),
                    EditorAction::StepForward => player.step_forward(now),
                    EditorAction::AudioChanged => {
                        editor.preview_audio(player);
                    }
                    EditorAction::StartOver => {
                        editor.start_over();
                        editor.preview_audio(player);
                        self.osd.show("Started over");
                    }
                    _ => {}
                }
            }
        }
    }
}

impl VibePlayerApp {
    /// Saves the frame on screen as a picture; in the editor, turned and cropped as exported.
    pub(crate) fn take_snapshot(&mut self) {
        let Some(at) = self.playhead() else {
            return;
        };
        let Some(opened) = self.session.as_ref().and_then(|s| s.player.opened()) else {
            return;
        };
        if opened.video.is_none() {
            self.osd.show("There's no picture to save");
            return;
        }
        if self.snapshots.is_busy() {
            return;
        }
        let source = opened.info.path.clone();
        let (turn, crop) = match &self.editor {
            Some(editor) => (editor.turn(), editor.crop().zip(editor.frame_size())),
            None => (media::Rotation::None, None),
        };
        self.snapshots.start(SnapshotRequest {
            source,
            at,
            turn,
            crop,
            folder: self.settings.snapshot_folder.clone(),
        });
        self.osd.show("Saving the frame…");
    }

    pub(crate) fn poll_snapshot(&mut self) {
        match self.snapshots.poll() {
            Some(Ok(path)) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.osd.show(format!("Saved {name}"));
            }
            Some(Err(error)) => {
                library::log::error(format!("snapshot failed: {error}"));
                self.osd.show("Couldn't save the frame");
            }
            None => {}
        }
    }

    /// In preview mode, playing skips what the export leaves out and pauses at its end.
    pub(crate) fn follow_preview(&mut self) {
        let (Some(editor), Some(session)) = (&self.editor, &mut self.session) else {
            return;
        };
        let player = &mut session.player;
        if !editor.preview_mode || !player.is_playing() || player.is_seeking() {
            return;
        }
        let position = player.position();
        match editor
            .kept_ranges()
            .iter()
            .find(|&&(_, end)| position < end)
        {
            Some(&(start, _)) if position + PREVIEW_SLACK < start => {
                player.seek(start, SeekMode::Exact);
            }
            Some(_) => {}
            None => player.pause(),
        }
    }

    /// Plays or pauses; in preview mode, playing from past the edit's end starts it over.
    pub(crate) fn toggle_play_in_editor(&mut self, now: Instant) {
        let (Some(editor), Some(session)) = (&self.editor, &mut self.session) else {
            return;
        };
        let player = &mut session.player;
        if editor.preview_mode
            && !player.is_playing()
            && let Some(start) = editor.preview_restart(player.position())
        {
            player.seek(start, SeekMode::Exact);
        }
        player.toggle_play(now);
    }

    pub(crate) fn toggle_preview_mode(&mut self) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.preview_mode = !editor.preview_mode;
        editor.store_preferences(&mut self.settings.editor);
        let on = editor.preview_mode;
        self.save_settings();
        self.osd.show(if on {
            "Preview on: playing plays the edit"
        } else {
            "Preview off"
        });
    }
}

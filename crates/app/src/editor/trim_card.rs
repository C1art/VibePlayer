//! The Trim tool: start and end, splitting into pieces, and how kept pieces are saved.

use ::export::PieceLayout;
use cut::Ticks;
use eframe::egui::{self, RichText};
use playback::SeekMode;

use super::panel::{clock, row};
use super::{Editor, EditorAction};
use crate::icons::Icon;
use crate::theme;
use crate::widgets::{self, Kind, Segment, button, button_enabled, chip, icon_button};

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    position: Ticks,
    actions: &mut Vec<EditorAction>,
) {
    points(ui, editor, actions);
    pieces(ui, editor, position, actions);
    if !editor.is_audio_only() {
        cut_switches(ui, editor, actions);
    }
}

fn points(ui: &mut egui::Ui, editor: &Editor, actions: &mut Vec<EditorAction>) {
    row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        dim(ui, "Start");
        if chip(ui, &clock(editor.start))
            .on_hover_text("Go to the start")
            .interact(egui::Sense::click())
            .clicked()
        {
            actions.push(EditorAction::Seek(editor.start, SeekMode::Exact));
        }
        if !editor.is_audio_only() {
            ui.spacing_mut().item_spacing.x = 0.0;
            if icon_button(ui, Icon::SkipBack, 28.0, "Start at the previous keyframe").clicked() {
                actions.push(EditorAction::StartToKeyframe { forward: false });
            }
            if icon_button(ui, Icon::SkipForward, 28.0, "Start at the next keyframe").clicked() {
                actions.push(EditorAction::StartToKeyframe { forward: true });
            }
            ui.spacing_mut().item_spacing.x = 6.0;
        }
        ui.add_space(14.0);
        dim(ui, "End");
        if chip(ui, &clock(editor.end))
            .on_hover_text("Go to the end")
            .interact(egui::Sense::click())
            .clicked()
        {
            actions.push(EditorAction::Seek(editor.end, SeekMode::Exact));
        }
    });
}

fn pieces(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    position: Ticks,
    actions: &mut Vec<EditorAction>,
) {
    let pieces = editor.pieces();
    row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let inside = position > editor.start && position < editor.end;
        if button_enabled(ui, Kind::Secondary, Some(Icon::Scissors), "Split", inside)
            .on_hover_text(format!(
                "Split the clip at the playhead ({})",
                editor.split_shortcut
            ))
            .on_disabled_hover_text("Move the playhead inside the clip to split it")
            .clicked()
        {
            actions.push(EditorAction::Split);
        }
        let several = pieces.len() > 1;
        let kept = several && editor.kept_at(position);
        let label = if !several || kept {
            "Drop piece"
        } else {
            "Keep piece"
        };
        if button_enabled(ui, Kind::Secondary, None, label, several)
            .on_hover_text("Keep or drop the piece under the playhead (D)")
            .on_disabled_hover_text("Split the clip first")
            .clicked()
        {
            actions.push(EditorAction::TogglePiece);
        }
        if several
            && button(ui, Kind::Ghost, None, "Join all")
                .on_hover_text("Remove every split")
                .clicked()
        {
            editor.clear_splits();
        }
        if editor.kept_ranges().len() > 1 {
            ui.add_space(12.0);
            let picked = usize::from(editor.layout == PieceLayout::Separate);
            let segments = [
                Segment {
                    label: "One file",
                    tooltip: "Save the kept pieces back to back in one file",
                    marked: false,
                },
                Segment {
                    label: "Separate files",
                    tooltip: "Save each kept piece as its own numbered file",
                    marked: false,
                },
            ];
            if let Some(index) = widgets::segmented(ui, &segments, picked) {
                editor.layout = if index == 1 {
                    PieceLayout::Separate
                } else {
                    PieceLayout::Joined
                };
                editor.result = None;
            }
        }
    });
}

fn cut_switches(ui: &mut egui::Ui, editor: &mut Editor, actions: &mut Vec<EditorAction>) {
    row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 24.0;
        if widgets::toggle(ui, &mut editor.snap_to_keyframes, "Snap to keyframes")
            .on_hover_text(
                "The start and splits stick to keyframes, where a lossless cut can begin",
            )
            .changed()
        {
            actions.push(EditorAction::PreferencesChanged);
        }
        let reencoded = editor.reencodes();
        let available = editor.smart_cut_unavailable.is_none() && !reencoded;
        let response = widgets::toggle_enabled(
            ui,
            &mut editor.smart_cut,
            "Frame-accurate starts (smart cut)",
            available,
        );
        let reason = match &editor.smart_cut_unavailable {
            Some(reason) => Some(reason.clone()),
            None if reencoded => {
                Some("Crop and speed re-encode the whole video, so every cut is exact".into())
            }
            None => None,
        };
        let response = match reason {
            Some(reason) => response
                .on_disabled_hover_text(reason.clone())
                .on_hover_text(reason),
            None => response.on_hover_text(
                "Re-encodes only the frames from each start up to the next keyframe; the rest \
                 is still copied",
            ),
        };
        if response.changed() {
            editor.result = None;
            actions.push(EditorAction::PreferencesChanged);
        }
    });
}

fn dim(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(theme::TEXT_DIM));
}

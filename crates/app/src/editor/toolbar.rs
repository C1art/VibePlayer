//! The header above the picture and the toolbar above the timeline.

use cut::Ticks;
use eframe::egui::{self, Align, Layout, Rect, RichText, pos2, vec2};

use super::layout::TOOLBAR_HEIGHT;
use super::panel::clock;
use super::summary::Summary;
use super::{Editor, EditorAction};
use crate::icons::Icon;
use crate::pickers::icon_toggle;
use crate::theme;
use crate::widgets::{self, Kind, badge, button, button_enabled, icon_button};

/// Leaving on the left with the file's name; opening another file and settings on the right.
pub(super) fn header(
    ui: &mut egui::Ui,
    rect: Rect,
    editor: &Editor,
    actions: &mut Vec<EditorAction>,
) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(12.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.x = 8.0;
    if button(ui, Kind::Ghost, Some(Icon::Back), "Player")
        .on_hover_text("Back to the player (E); your edits are kept")
        .clicked()
    {
        actions.push(EditorAction::Close);
    }
    let name = editor
        .source()
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if icon_button(ui, Icon::Settings, 32.0, "Settings (Ctrl + ,)").clicked() {
            actions.push(EditorAction::ToggleSettings);
        }
        if icon_button(ui, Icon::Folder, 32.0, "Open another file (Ctrl + O)").clicked() {
            actions.push(EditorAction::OpenFile);
        }
        ui.add_space(6.0);
        if button_enabled(ui, Kind::Ghost, None, "Start over", editor.is_edited())
            .on_hover_text("Clear every edit on this file (Ctrl + Z brings them back)")
            .clicked()
        {
            actions.push(EditorAction::StartOver);
        }
        let busy = match (editor.keyframes_complete(), editor.waveform_complete()) {
            (false, _) => Some("Finding keyframes…"),
            (true, false) => Some("Reading audio…"),
            (true, true) => None,
        };
        if let Some(busy) = busy {
            ui.add_space(10.0);
            ui.spinner();
            ui.label(RichText::new(busy).size(12.5).color(theme::TEXT_DIM));
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(name).size(14.5).strong()).truncate());
        });
    });
}

/// The bottom area cut into the toolbar and the timeline under it.
pub(super) fn split_bottom(bottom: Rect) -> (Rect, Rect) {
    let toolbar = Rect::from_min_size(bottom.min, vec2(bottom.width(), TOOLBAR_HEIGHT));
    let timeline = Rect::from_min_max(
        pos2(bottom.left() + 16.0, toolbar.bottom()),
        pos2(bottom.right() - 16.0, bottom.bottom() - 10.0),
    );
    (toolbar, timeline)
}

/// Playback and the time on the left, cutting in the middle, saving on the right.
pub(super) fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    editor: &mut Editor,
    position: Ticks,
    playing: bool,
    summary: &Summary,
    actions: &mut Vec<EditorAction>,
) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(12.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.x = 4.0;
    let play = if playing { Icon::Pause } else { Icon::Play };
    if icon_button(ui, play, 36.0, "Play / pause (Space)").clicked() {
        actions.push(EditorAction::TogglePlay);
    }
    if !editor.is_audio_only() {
        if icon_button(ui, Icon::StepBack, 32.0, "Previous frame (,)").clicked() {
            actions.push(EditorAction::StepBack);
        }
        if icon_button(ui, Icon::StepForward, 32.0, "Next frame (.)").clicked() {
            actions.push(EditorAction::StepForward);
        }
    }
    ui.add_space(6.0);
    ui.label(RichText::new(clock(position)).monospace().size(13.5));
    ui.label(
        RichText::new(format!("/ {}", clock(editor.duration())))
            .monospace()
            .size(12.5)
            .color(theme::TEXT_DIM),
    );
    separator(ui);
    cutting(ui, editor, position, actions);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        saving(ui, editor, summary, actions);
    });
}

fn cutting(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    position: Ticks,
    actions: &mut Vec<EditorAction>,
) {
    let inside = position > editor.start() && position < editor.end();
    if button_enabled(ui, Kind::Secondary, Some(Icon::Scissors), "Split", inside)
        .on_hover_text(format!(
            "Cut the clip in two at the playhead ({})",
            editor.split_shortcut
        ))
        .on_disabled_hover_text("Move the playhead inside the clip to split it")
        .clicked()
    {
        actions.push(EditorAction::Split);
    }
    let several = editor.pieces().len() > 1;
    let kept = editor.kept_at(position);
    let label = if !several || kept {
        "Delete piece"
    } else {
        "Restore piece"
    };
    if button_enabled(ui, Kind::Secondary, None, label, several)
        .on_hover_text("Leave the piece under the playhead out of the export, or bring it back (D)")
        .on_disabled_hover_text("Split the clip first")
        .clicked()
    {
        actions.push(EditorAction::TogglePiece);
    }
    ui.add_space(4.0);
    if !editor.is_audio_only()
        && icon_toggle(
            ui,
            Icon::Magnet,
            &mut editor.snap_to_keyframes,
            "Snap to keyframes: the start and splits stick to keyframes, where a cut stays \
             lossless",
        )
        .changed()
    {
        actions.push(EditorAction::PreferencesChanged);
    }
    ui.add_enabled_ui(editor.can_undo(), |ui| {
        if icon_button(ui, Icon::Undo, 32.0, "Undo (Ctrl + Z)").clicked() {
            actions.push(EditorAction::Undo);
        }
    });
    ui.add_enabled_ui(editor.can_redo(), |ui| {
        if icon_button(ui, Icon::Redo, 32.0, "Redo (Ctrl + Y)").clicked() {
            actions.push(EditorAction::Redo);
        }
    });
}

/// Laid out right to left.
fn saving(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    summary: &Summary,
    actions: &mut Vec<EditorAction>,
) {
    // A narrow window keeps the buttons and drops their words.
    let compact = ui.available_width() < 360.0;
    if editor.is_exporting() {
        if button(ui, Kind::Secondary, None, "Cancel").clicked() {
            actions.push(EditorAction::Cancel);
        }
        ui.add(
            egui::ProgressBar::new(editor.export_fraction())
                .desired_width(if compact { 80.0 } else { 160.0 })
                .desired_height(8.0)
                .corner_radius(4.0),
        );
        ui.ctx().request_repaint();
    } else if widgets::button(ui, Kind::Primary, Some(Icon::Export), "Export")
        .on_hover_text("Choose what to save and where")
        .clicked()
    {
        editor.export_open = true;
    }
    let preview = "Preview mode (P): playing plays the edit, skipping deleted pieces and \
                   stopping at the end";
    let kind = if editor.preview_mode {
        Kind::Toggled
    } else {
        Kind::Secondary
    };
    let toggled = if compact {
        let mut on = editor.preview_mode;
        icon_toggle(ui, Icon::Play, &mut on, preview).clicked()
    } else {
        button(ui, kind, Some(Icon::Play), "Preview")
            .on_hover_text(preview)
            .clicked()
    };
    if toggled {
        actions.push(EditorAction::TogglePreviewMode);
    }
    if !editor.is_audio_only()
        && icon_button(
            ui,
            Icon::Camera,
            32.0,
            "Save this frame as a picture (Ctrl + Shift + S)",
        )
        .clicked()
    {
        actions.push(EditorAction::Snapshot);
    }
    if compact {
        return;
    }
    let (word, color) = summary.badge;
    let explained: Vec<&str> = [summary.video.as_ref(), summary.audio.as_ref()]
        .into_iter()
        .flatten()
        .chain(std::iter::once(&summary.cuts))
        .map(|line| line.text.as_str())
        .collect();
    badge(ui, word, color).on_hover_text(explained.join("\n"));
}

fn separator(ui: &mut egui::Ui) {
    ui.add_space(8.0);
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 24.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::BORDER);
    ui.add_space(8.0);
}

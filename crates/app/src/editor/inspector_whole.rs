//! The inspector's bottom half, for the whole video: start and end, turning the picture, and
//! which audio tracks are kept, mixed, evened out and moved against the picture.

use cut::Ticks;
use eframe::egui::{self, Align, Layout, RichText};
use media::Rotation;
use playback::SeekMode;
use style::{Kind, section_title, value_chip};

use super::inspector::dim;
use super::panel::clock;
use super::whole::MAX_AUDIO_SHIFT;
use super::{Editor, EditorAction};
use crate::icons::Icon;
use crate::widgets::{self, button, icon_button};

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    position: Ticks,
    actions: &mut Vec<EditorAction>,
) {
    let whole = if editor.is_audio_only() {
        "Whole file"
    } else {
        "Whole video"
    };
    ui.label(RichText::new(whole).size(15.0).strong());
    trim(ui, editor, position, actions);
    if editor.frame_size().is_some() {
        rotate(ui, editor);
    }
    if !editor.audio_streams().is_empty() {
        tracks(ui, editor, actions);
    }
}

fn trim(ui: &mut egui::Ui, editor: &Editor, position: Ticks, actions: &mut Vec<EditorAction>) {
    ui.add_space(6.0);
    section_title(ui, "Start and end");
    for start in [true, false] {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (label, at) = if start {
                ("Start", editor.start())
            } else {
                ("End", editor.end())
            };
            ui.allocate_ui_with_layout(
                egui::vec2(38.0, 32.0),
                Layout::left_to_right(Align::Center),
                |ui| dim(ui, label),
            );
            if value_chip(ui, &clock(at))
                .on_hover_text("Go there")
                .interact(egui::Sense::click())
                .clicked()
            {
                actions.push(EditorAction::Seek(at, SeekMode::Exact));
            }
            let can_set = if start {
                position < editor.end()
            } else {
                position > editor.start()
            };
            if widgets::button_enabled(ui, Kind::Ghost, None, "Set here", can_set)
                .on_hover_text(if start {
                    "Start at the playhead (I)"
                } else {
                    "End at the playhead (O)"
                })
                .clicked()
            {
                actions.push(EditorAction::SetPoint { start });
            }
            if start && !editor.is_audio_only() {
                ui.spacing_mut().item_spacing.x = 0.0;
                if icon_button(ui, Icon::SkipBack, 26.0, "Start at the previous keyframe").clicked()
                {
                    actions.push(EditorAction::StartToKeyframe { forward: false });
                }
                if icon_button(ui, Icon::SkipForward, 26.0, "Start at the next keyframe").clicked()
                {
                    actions.push(EditorAction::StartToKeyframe { forward: true });
                }
            }
        });
    }
    let kept = editor.kept_ranges().len();
    let pieces = if kept > 1 {
        format!(" in {kept} pieces")
    } else {
        String::new()
    };
    dim(
        ui,
        &format!("Exports {}{pieces}", clock(editor.output_length())),
    );
}

fn rotate(ui: &mut egui::Ui, editor: &mut Editor) {
    ui.add_space(6.0);
    section_title(ui, "Rotate");
    ui.horizontal(|ui| {
        if icon_button(ui, Icon::RotateLeft, 32.0, "Turn left").clicked() {
            editor.rotate(false);
        }
        if icon_button(ui, Icon::RotateRight, 32.0, "Turn right").clicked() {
            editor.rotate(true);
        }
        let turned = match editor.turn() {
            Rotation::None => "Not turned",
            Rotation::Clockwise90 => "Turned right",
            Rotation::Half => "Upside down",
            Rotation::Clockwise270 => "Turned left",
        };
        dim(ui, turned);
    });
}

fn tracks(ui: &mut egui::Ui, editor: &mut Editor, actions: &mut Vec<EditorAction>) {
    ui.add_space(6.0);
    section_title(ui, "Audio");
    let streams: Vec<_> = editor
        .audio_tracks()
        .map(|(stream, short, full)| (stream, short.to_owned(), full.to_owned()))
        .collect();
    // An audio file without its audio would be empty.
    if !editor.is_audio_only() || streams.len() > 1 {
        for (stream, short, full) in &streams {
            let mut kept = editor.track_kept(*stream);
            let label = if streams.len() == 1 {
                "Keep the audio".to_owned()
            } else {
                format!("Keep {short}")
            };
            if style::toggle(ui, &mut kept, &label)
                .on_hover_text(full.as_str())
                .changed()
            {
                editor.set_track_kept(*stream, kept);
                actions.push(EditorAction::AudioChanged);
            }
        }
    }
    let kept = editor.kept_tracks().len();
    if kept == 0 {
        return;
    }
    if kept > 1 {
        let mut merge = editor.merges_tracks();
        if style::toggle(ui, &mut merge, "Mix into one track")
            .on_hover_text("Export the kept tracks as a single track")
            .changed()
        {
            editor.set_merge_tracks(merge);
        }
    }
    let mut normalize = editor.normalizes();
    if style::toggle(ui, &mut normalize, "Even out loudness")
        .on_hover_text("Brings the sound to a standard loudness (−14 LUFS) without clipping")
        .changed()
    {
        editor.set_normalize(normalize);
    }
    if !editor.is_audio_only() {
        delay(ui, editor);
    }
}

/// Moves the sound against the picture, to fix audio that is out of sync.
fn delay(ui: &mut egui::Ui, editor: &mut Editor) {
    ui.horizontal(|ui| {
        ui.label("Audio delay")
            .on_hover_text("Positive plays the sound later, negative earlier");
        let limit = MAX_AUDIO_SHIFT.0 as f64 / 1e6;
        let mut seconds = editor.audio_shift().0 as f64 / 1e6;
        let response = ui.add(
            egui::DragValue::new(&mut seconds)
                .speed(0.01)
                .range(-limit..=limit)
                .fixed_decimals(2)
                .suffix(" s"),
        );
        if response.changed() {
            editor.set_audio_shift(Ticks((seconds * 1e6).round() as i64));
        }
        if editor.audio_shift() != Ticks::ZERO && button(ui, Kind::Ghost, None, "Reset").clicked() {
            editor.set_audio_shift(Ticks::ZERO);
        }
    });
}

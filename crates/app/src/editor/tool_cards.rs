//! The Crop and Speed tools.

use cut::{Aspect, Ticks};
use eframe::egui::{self, RichText};
use media::Speed;

use super::panel::{clock, row};
use super::{Editor, EditorAction};
use crate::actions::SPEEDS;
use crate::controls::format_speed;
use crate::theme;
use crate::widgets::{self, Kind, Segment, button_enabled, chip, menu_pill};

pub(super) fn crop(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some((width, height)) = editor.frame_size() else {
        return;
    };
    row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        dim(ui, "Shape");
        let segments = Aspect::ALL.map(|aspect| Segment {
            label: aspect.label(),
            tooltip: match aspect {
                Aspect::Free => "Any shape",
                Aspect::Wide => "Widescreen",
                Aspect::Tall => "Portrait, for phones",
                Aspect::Square => "Square",
            },
            marked: false,
        });
        let picked = Aspect::ALL
            .iter()
            .position(|&aspect| aspect == editor.aspect)
            .unwrap_or(0);
        if let Some(index) = widgets::segmented(ui, &segments, picked) {
            editor.set_aspect(Aspect::ALL[index]);
        }
        ui.add_space(8.0);
        if button_enabled(ui, Kind::Ghost, None, "Reset", editor.crop().is_some())
            .on_hover_text("Keep the whole picture")
            .clicked()
        {
            editor.set_crop(None);
            editor.aspect = Aspect::Free;
        }
    });
    row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        dim(ui, "Size");
        let (kept_width, kept_height) = editor
            .crop()
            .map_or((width, height), |crop| (crop.width, crop.height));
        chip(ui, &format!("{kept_width} × {kept_height}"));
        dim(ui, &format!("of {width} × {height}"));
    });
}

pub(super) fn speed(ui: &mut egui::Ui, editor: &mut Editor, actions: &mut Vec<EditorAction>) {
    let current = editor.speed();
    let label = |percent: u16| format!("{}×", format_speed(Speed::from_percent(percent)));
    let labels: Vec<String> = SPEEDS.iter().map(|&percent| label(percent)).collect();
    let mut chosen = None;
    row(ui, |ui| {
        let segments: Vec<Segment<'_>> = labels
            .iter()
            .map(|label| Segment {
                label,
                tooltip: "",
                marked: false,
            })
            .collect();
        let picked = SPEEDS
            .iter()
            .position(|&percent| percent == current.percent())
            .unwrap_or(usize::MAX);
        // Too narrow for every speed side by side: a menu instead.
        if ui.available_width() >= 60.0 * SPEEDS.len() as f32 {
            chosen = widgets::segmented(ui, &segments, picked).map(|index| SPEEDS[index]);
        } else {
            let response = menu_pill(ui, &label(current.percent()), "Speed of the export");
            egui::Popup::menu(&response).show(|ui| {
                for &percent in SPEEDS.iter().rev() {
                    if ui
                        .selectable_label(percent == current.percent(), label(percent))
                        .clicked()
                    {
                        chosen = Some(percent);
                    }
                }
            });
        }
    });
    if let Some(percent) = chosen {
        editor.set_speed(Speed::from_percent(percent));
        actions.push(EditorAction::SpeedChanged);
    }
    let kept: Ticks = editor
        .kept_ranges()
        .iter()
        .map(|&(start, end)| end - start)
        .fold(Ticks::ZERO, |sum, length| sum + length);
    let faster = editor.speed().media_to_wall(kept);
    let length = if faster == kept {
        format!("Length {}", clock(kept))
    } else {
        format!("Length {} (was {})", clock(faster), clock(kept))
    };
    row(ui, |ui| {
        dim(ui, &length);
        dim(ui, "· the audio keeps its pitch");
    });
}

fn dim(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(theme::TEXT_DIM));
}

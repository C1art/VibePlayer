//! The inspector beside the picture. Its top half edits the piece under the playhead (or the
//! whole clip before any split): crop, speed and sound. Its bottom half edits the whole video.

use cut::{Aspect, Ticks};
use eframe::egui::{self, Margin, Rect, RichText};
use media::{Decibels, Sound, Speed, TrackEdit};
use playback::AudioSelection;

use super::edits::PieceSetting;
use super::panel::clock;
use super::{Editor, EditorAction};
use crate::actions::SPEEDS;
use crate::controls::format_speed;
use crate::pickers::chips;
use crate::theme;
use crate::widgets::{self, Kind, balance_slider, button_enabled, menu_pill, section_title};

pub(super) fn show(
    ui: &mut egui::Ui,
    rect: Rect,
    editor: &mut Editor,
    position: Ticks,
    actions: &mut Vec<EditorAction>,
) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(&mut child, |ui| {
            egui::Frame::new()
                .inner_margin(Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 8.0;
                    piece_header(ui, editor);
                    if editor.frame_size().is_some() {
                        crop(ui, editor);
                    }
                    speed(ui, editor);
                    if !editor.audio_streams().is_empty() {
                        sound(ui, editor, actions);
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(2.0);
                    super::inspector_whole::show(ui, editor, position, actions);
                });
        });
}

/// Which piece the controls below edit, whether it is kept, and joining it to its neighbours.
fn piece_header(ui: &mut egui::Ui, editor: &mut Editor) {
    let pieces = editor.pieces();
    let Some((number, count)) = editor.piece_number() else {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Whole clip").size(15.0).strong());
            dim(ui, &clock(editor.end() - editor.start()));
        });
        return;
    };
    let Some(piece) = pieces.get(number - 1) else {
        return;
    };
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("Piece {number} of {count}"))
                .size(15.0)
                .strong(),
        );
        dim(
            ui,
            &format!("{} – {}", clock(piece.start), clock(piece.end)),
        );
    });
    let mut kept = piece.kept;
    if widgets::toggle(ui, &mut kept, "Include in the export")
        .on_hover_text("Off leaves this piece out (D)")
        .changed()
    {
        editor.toggle_piece(piece.start);
    }
    let (start, end) = (piece.start, piece.end);
    ui.horizontal(|ui| {
        let before = number > 1;
        let after = number < count;
        if button_enabled(ui, Kind::Ghost, None, "Join with previous", before)
            .on_hover_text("Remove the split at the start of this piece")
            .clicked()
        {
            editor.remove_split(start);
        }
        if button_enabled(ui, Kind::Ghost, None, "Join with next", after)
            .on_hover_text("Remove the split at the end of this piece")
            .clicked()
        {
            editor.remove_split(end);
        }
    });
}

/// A section's title, with "Apply to all" on the right when other pieces differ.
fn title(ui: &mut egui::Ui, editor: &mut Editor, text: &str, setting: PieceSetting) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        section_title(ui, text);
        if editor.piece_number().is_some() && !editor.matches_everywhere(setting) {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .link(RichText::new("Apply to all pieces").size(12.0))
                    .on_hover_text("Give every piece this piece's setting")
                    .clicked()
                {
                    editor.apply_to_all(setting);
                }
            });
        }
    });
}

fn crop(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some((width, height)) = editor.frame_size() else {
        return;
    };
    title(ui, editor, "Crop", PieceSetting::Crop);
    let labels: Vec<&str> = std::iter::once("Off")
        .chain(Aspect::ALL.iter().map(|aspect| aspect.label()))
        .collect();
    let on = editor.is_cropping();
    let picked = on.then(|| {
        1 + Aspect::ALL
            .iter()
            .position(|&aspect| aspect == editor.aspect)
            .unwrap_or(0)
    });
    match chips(ui, &labels, Some(picked.unwrap_or(0))) {
        Some(0) => {
            editor.set_crop(None);
            editor.set_cropping(false);
            editor.aspect = Aspect::Free;
        }
        Some(index) => {
            editor.set_cropping(true);
            editor.set_aspect(Aspect::ALL[index - 1]);
        }
        None => {}
    }
    if let Some(crop) = editor.crop() {
        dim(
            ui,
            &format!(
                "Keeps {} × {} of {width} × {height}",
                crop.width, crop.height
            ),
        );
    }
}

fn speed(ui: &mut egui::Ui, editor: &mut Editor) {
    title(ui, editor, "Speed", PieceSetting::Speed);
    let current = editor.speed();
    let labels: Vec<String> = SPEEDS
        .iter()
        .map(|&percent| format!("{}×", format_speed(Speed::from_percent(percent))))
        .collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let picked = SPEEDS
        .iter()
        .position(|&percent| percent == current.percent());
    if let Some(index) = chips(ui, &labels, picked) {
        editor.set_speed(Speed::from_percent(SPEEDS[index]));
    }
    if editor.speed() != Speed::NORMAL {
        let pieces = editor.pieces();
        let length = editor
            .piece_number()
            .and_then(|(number, _)| pieces.get(number - 1))
            .map_or(editor.end() - editor.start(), |piece| {
                piece.end - piece.start
            });
        dim(
            ui,
            &format!(
                "Lasts {} instead of {}, the pitch kept",
                clock(editor.speed().media_to_wall(length)),
                clock(length)
            ),
        );
    }
}

/// The piece's volume, mute and EQ, for the track in view or all of them.
fn sound(ui: &mut egui::Ui, editor: &mut Editor, actions: &mut Vec<EditorAction>) {
    title(ui, editor, "Sound", PieceSetting::Audio);
    if editor.audio_streams().len() > 1 {
        track_picker(ui, editor, actions);
    }
    let shown = editor.shown_edit();
    if editor.viewed_edits_differ() {
        dim(
            ui,
            "The tracks differ here; a change applies to all of them.",
        );
    }
    if shown.is_removed() {
        dim(ui, "This track is left out of the export.");
        return;
    }
    let mut muted = shown.sound == Sound::Muted;
    if widgets::toggle(ui, &mut muted, "Mute").changed() {
        let sound = if muted { Sound::Muted } else { Sound::On };
        editor.edit_audio(|edit| edit.sound = sound);
        actions.push(EditorAction::AudioChanged);
    }
    ui.add_enabled_ui(!muted, |ui| {
        level(ui, editor, shown, Band::Volume, actions);
        egui::CollapsingHeader::new(RichText::new("Equalizer").size(13.0))
            .id_salt("equalizer")
            .default_open(!shown.equalizer.is_flat())
            .show(ui, |ui| {
                for band in [Band::Bass, Band::Mid, Band::Treble] {
                    level(ui, editor, shown, band, actions);
                }
            });
    });
}

#[derive(Clone, Copy)]
enum Band {
    Volume,
    Bass,
    Mid,
    Treble,
}

impl Band {
    fn label(self) -> &'static str {
        match self {
            Band::Volume => "Volume",
            Band::Bass => "Bass",
            Band::Mid => "Mid",
            Band::Treble => "Treble",
        }
    }

    /// The slider's range either side of zero, in dB.
    fn limit(self) -> f32 {
        match self {
            Band::Volume => 20.0,
            Band::Bass | Band::Mid | Band::Treble => 12.0,
        }
    }

    fn of(self, edit: &mut TrackEdit) -> &mut Decibels {
        match self {
            Band::Volume => &mut edit.gain,
            Band::Bass => &mut edit.equalizer.bass,
            Band::Mid => &mut edit.equalizer.mid,
            Band::Treble => &mut edit.equalizer.treble,
        }
    }
}

fn level(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    shown: TrackEdit,
    band: Band,
    actions: &mut Vec<EditorAction>,
) {
    let current = *band.of(&mut shown.clone());
    let value = f32::from(current.0) / 10.0;
    let changed = balance_slider(ui, band.label(), value, band.limit(), |v| {
        format!("{v:+.1} dB")
    });
    if let Some(new) = changed {
        let tenths = Decibels(((new * 2.0).round() * 5.0) as i16);
        if tenths != current {
            editor.edit_audio(|edit| *band.of(edit) = tenths);
            actions.push(EditorAction::AudioChanged);
        }
    }
}

/// Chooses between hearing and editing every track together, or one track on its own.
fn track_picker(ui: &mut egui::Ui, editor: &mut Editor, actions: &mut Vec<EditorAction>) {
    let view = editor.audio_view();
    let current = match view {
        AudioSelection::All => "All tracks".to_owned(),
        AudioSelection::Track(stream) => editor
            .audio_tracks()
            .find(|(s, _, _)| *s == stream)
            .map_or_else(|| "Track".to_owned(), |(_, short, _)| short.to_owned()),
    };
    let response = menu_pill(ui, &current, "Which track to hear and edit");
    let mut picked = None;
    egui::Popup::menu(&response).show(|ui| {
        ui.set_min_width(220.0);
        if ui
            .selectable_label(view == AudioSelection::All, "All tracks")
            .clicked()
        {
            picked = Some(AudioSelection::All);
        }
        for (stream, _, full) in editor.audio_tracks() {
            let track = AudioSelection::Track(stream);
            if ui.selectable_label(view == track, full).clicked() {
                picked = Some(track);
            }
        }
    });
    if let Some(picked) = picked.filter(|picked| *picked != view) {
        editor.set_audio_view(picked);
        actions.push(EditorAction::AudioChanged);
    }
}

pub(super) fn dim(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(theme::TEXT_DIM));
}

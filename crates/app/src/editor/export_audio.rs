//! The export window's Format row for audio alone: the source's own codec, MP3, M4A, FLAC or
//! WAV.

use eframe::egui;
use library::AudioFormatChoice;

use super::Editor;
use super::export_dialog::labelled;
use super::output::FormatBlocker;
use crate::pickers::chip;

/// The formats offered for audio alone, each with what it's for.
const AUDIO_FORMATS: [(AudioFormatChoice, &str, &str); 4] = [
    (AudioFormatChoice::Mp3, "MP3", "Plays everywhere"),
    (
        AudioFormatChoice::M4a,
        "M4A",
        "AAC: sounds better than MP3 at the same size and plays almost everywhere",
    ),
    (
        AudioFormatChoice::Flac,
        "FLAC",
        "Lossless and smaller than WAV. Doesn't improve MP3 or AAC audio",
    ),
    (
        AudioFormatChoice::Wav,
        "WAV",
        "Uncompressed, for other editing software; large files. Doesn't improve MP3 or AAC audio",
    ),
];

/// The source's own codec or another format, for an export with no video.
pub(super) fn audio_format(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let blocker = editor.format_blocker();
    let offered: Vec<_> = AUDIO_FORMATS
        .iter()
        .filter(|(choice, ..)| editor.offers(*choice))
        .collect();
    if blocker == Some(FormatBlocker::NotOffered) || offered.is_empty() {
        return false;
    }
    let extension = match editor.source().extension() {
        Some(extension) if editor.is_audio_only() => extension.to_string_lossy().to_lowercase(),
        _ => editor.audio_extension().to_owned(),
    };
    let same = format!("Same (.{extension})");
    let current = editor.format_choice();
    let mut picked = None;
    ui.add_enabled_ui(blocker.is_none(), |ui| {
        labelled(ui, "Format", |ui| {
            let same_chip = chip(ui, &same, current == AudioFormatChoice::Same)
                .on_hover_text("Copied when nothing else changes it: no quality loss");
            if same_chip.clicked() {
                picked = Some(AudioFormatChoice::Same);
            }
            for &&(choice, label, what) in &offered {
                if chip(ui, label, current == choice)
                    .on_hover_text(what)
                    .clicked()
                {
                    picked = Some(choice);
                }
            }
        });
    })
    .response
    .on_disabled_hover_text("These formats hold one track: keep one, or mix them into one");
    match picked {
        Some(choice) if choice != current => {
            editor.choices.audio_format = choice;
            true
        }
        _ => false,
    }
}

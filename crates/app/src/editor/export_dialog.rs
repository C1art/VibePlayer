//! The export window: what to make (video, audio only or a GIF) and how, a plain summary of
//! what will be copied or re-encoded, then progress and the saved file.

use ::export::PieceLayout;
use cut::VideoQuality;
use eframe::egui::{self, Align, Layout, RichText, vec2};
use library::{AudioFormatChoice, ContainerChoice, OutputChoice, SizeChoice};

use super::output::Mp3Blocker;
use super::panel::clock;
use super::summary::{Status, Summary};
use super::{Editor, EditorAction};
use crate::icons::Icon;
use crate::pickers::chips;
use crate::theme;
use crate::widgets::{self, Kind, button, button_enabled, section_title};

const WIDTH: f32 = 440.0;
/// Longer GIFs get very big.
const LONG_GIF_SECONDS: f64 = 30.0;

pub(super) fn show(
    ctx: &egui::Context,
    editor: &mut Editor,
    summary: &Summary,
    ready: bool,
    actions: &mut Vec<EditorAction>,
) {
    let modal = egui::Modal::new(egui::Id::unique("export window"))
        .frame(widgets::card_frame().inner_margin(22))
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Export").size(18.0).strong());
                let kept = editor.kept_ranges().len();
                let pieces = if kept > 1 {
                    format!(" · {kept} pieces")
                } else {
                    String::new()
                };
                ui.label(
                    RichText::new(format!("{}{pieces}", clock(editor.output_length())))
                        .color(theme::TEXT_DIM),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, Icon::Close, 28.0, "Close").clicked() {
                        editor.export_open = false;
                    }
                });
            });
            ui.add_space(4.0);
            let busy = editor.is_exporting();
            ui.add_enabled_ui(!busy, |ui| {
                if choices(ui, editor) {
                    editor.result = None;
                    actions.push(EditorAction::PreferencesChanged);
                }
            });
            ui.add_space(6.0);
            summary_box(ui, summary);
            ui.add_space(6.0);
            footer(ui, editor, ready, actions);
        });
    if modal.should_close() {
        editor.export_open = false;
    }
}

/// The choices for what is made. Returns whether one changed.
fn choices(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let mut changed = false;
    if !editor.is_audio_only() {
        let kinds = [
            OutputChoice::Video,
            OutputChoice::AudioOnly,
            OutputChoice::Gif,
        ];
        let picked = kinds
            .iter()
            .position(|&kind| kind == editor.output_choice());
        changed |= pick(
            ui,
            "Make",
            &["Video", "Audio only", "GIF"],
            picked,
            |index| {
                editor.choices.kind = kinds[index];
            },
        );
    }
    match editor.output_choice() {
        OutputChoice::Video if !editor.is_audio_only() => changed |= video(ui, editor),
        OutputChoice::Gif => changed |= gif(ui, editor),
        OutputChoice::Video | OutputChoice::AudioOnly => changed |= audio_format(ui, editor),
    }
    if editor.kept_ranges().len() > 1 {
        let picked = usize::from(editor.layout() == PieceLayout::Separate);
        let mut layout = None;
        changed |= pick(
            ui,
            "Pieces",
            &["One file", "A file each"],
            Some(picked),
            |index| {
                layout = Some(if index == 1 {
                    PieceLayout::Separate
                } else {
                    PieceLayout::Joined
                });
            },
        );
        if let Some(layout) = layout {
            editor.set_layout(layout);
        }
    }
    ui.add_space(4.0);
    if editor.output_choice() == OutputChoice::Video
        && !editor.is_audio_only()
        && editor.has_subtitles()
    {
        changed |=
            widgets::toggle(ui, &mut editor.choices.keep_subtitles, "Keep subtitles").changed();
    }
    if editor.output_choice() != OutputChoice::Gif {
        changed |= widgets::toggle(ui, &mut editor.choices.strip_metadata, "Remove metadata")
            .on_hover_text(
                "Leaves out the title, dates, places and camera details; track languages stay",
            )
            .changed();
    }
    changed
}

/// The source's own codec or MP3, for an export with no video.
fn audio_format(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let blocker = editor.mp3_blocker();
    // Already MP3: there's nothing to choose between.
    if blocker == Some(Mp3Blocker::NotOffered) || editor.audio_extension() == "mp3" {
        return false;
    }
    let extension = match editor.source().extension() {
        Some(extension) if editor.is_audio_only() => extension.to_string_lossy().to_lowercase(),
        _ => editor.audio_extension().to_owned(),
    };
    let same = format!("Same (.{extension})");
    let formats = [AudioFormatChoice::Same, AudioFormatChoice::Mp3];
    let picked = usize::from(editor.makes_mp3());
    let mut changed = false;
    ui.add_enabled_ui(blocker.is_none(), |ui| {
        changed = pick(
            ui,
            "Format",
            &[same.as_str(), "MP3"],
            Some(picked),
            |index| {
                editor.choices.audio_format = formats[index];
            },
        );
    })
    .response
    .on_disabled_hover_text("MP3 holds one track: keep one, or mix them into one");
    changed
}

fn video(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let mut changed = false;
    let source = editor
        .source()
        .extension()
        .map(|extension| format!("Same (.{})", extension.to_string_lossy().to_lowercase()))
        .unwrap_or_else(|| "Same".to_owned());
    let containers = [
        ContainerChoice::Same,
        ContainerChoice::Mp4,
        ContainerChoice::Mkv,
        ContainerChoice::Mov,
    ];
    let picked = containers
        .iter()
        .position(|&container| container == editor.choices.container);
    changed |= pick(
        ui,
        "Format",
        &[source.as_str(), "MP4", "MKV", "MOV"],
        picked,
        |index| editor.choices.container = containers[index],
    );
    // Only sizes smaller than the picture: nothing is scaled up.
    let short_side = editor
        .frame_size()
        .map_or(u32::MAX, |(width, height)| width.min(height));
    let mut sizes = vec![(SizeChoice::Original, "Original".to_owned())];
    for lines in [1080, 720, 480] {
        if lines < short_side {
            sizes.push((SizeChoice::Lines(lines), format!("{lines}p")));
        }
    }
    sizes.push((SizeChoice::FileSize, "Fit a file size".to_owned()));
    let labels: Vec<&str> = sizes.iter().map(|(_, label)| label.as_str()).collect();
    let picked = sizes
        .iter()
        .position(|(size, _)| *size == editor.choices.size)
        .or(Some(0));
    changed |= pick(ui, "Size", &labels, picked, |index| {
        editor.choices.size = sizes[index].0;
    });
    if editor.choices.size == SizeChoice::FileSize {
        ui.horizontal(|ui| {
            ui.add_space(LABEL_WIDTH + 8.0);
            ui.label("Under");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut editor.choices.file_size_mb)
                        .range(1..=4000)
                        .suffix(" MB"),
                )
                .changed();
        });
    }
    let reencoded = editor.reencodes_any_video();
    if reencoded && editor.choices.size != SizeChoice::FileSize {
        let picked = VideoQuality::ALL
            .iter()
            .position(|&quality| quality == editor.quality);
        let labels = VideoQuality::ALL.map(VideoQuality::label);
        changed |= pick(ui, "Quality", &labels, picked, |index| {
            editor.quality = VideoQuality::ALL[index];
        });
    }
    if !reencoded {
        let available = editor.smart_cut_unavailable.is_none();
        let response = widgets::toggle_enabled(
            ui,
            &mut editor.smart_cut,
            "Frame-accurate cuts (smart cut)",
            available,
        );
        let response = match &editor.smart_cut_unavailable {
            Some(reason) => response.on_disabled_hover_text(reason.as_str()),
            None => response.on_hover_text(
                "Re-encodes only the few frames from each cut to the next keyframe; the rest is \
                 copied",
            ),
        };
        changed |= response.changed();
    }
    changed
}

fn gif(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let mut changed = false;
    let rates = [10, 15, 24];
    let picked = rates
        .iter()
        .position(|&rate| rate == editor.choices.gif_frame_rate);
    changed |= pick(
        ui,
        "Smoothness",
        &["10 fps", "15 fps", "24 fps"],
        picked,
        |index| {
            editor.choices.gif_frame_rate = rates[index];
        },
    );
    let sizes = [320, 480, 640];
    let picked = sizes
        .iter()
        .position(|&size| size == editor.choices.gif_size);
    changed |= pick(
        ui,
        "Size",
        &["320 px", "480 px", "640 px"],
        picked,
        |index| {
            editor.choices.gif_size = sizes[index];
        },
    );
    if super::panel::seconds(editor.output_length()) > LONG_GIF_SECONDS {
        ui.label(
            RichText::new("Long GIFs get very large; under 30 seconds works best.")
                .size(12.5)
                .color(theme::keyframe()),
        );
    }
    changed
}

const LABEL_WIDTH: f32 = 84.0;

/// A labelled row of chips. Returns whether one was picked.
fn pick(
    ui: &mut egui::Ui,
    label: &str,
    labels: &[&str],
    picked: Option<usize>,
    mut on_pick: impl FnMut(usize),
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(LABEL_WIDTH, 28.0),
            Layout::left_to_right(Align::Center),
            |ui| section_title(ui, label),
        );
        ui.vertical(|ui| {
            if let Some(index) = chips(ui, labels, picked) {
                on_pick(index);
                changed = true;
            }
        });
    });
    changed
}

/// What happens to the video and audio, and where the cuts land.
fn summary_box(ui: &mut egui::Ui, summary: &Summary) {
    egui::Frame::new()
        .fill(theme::PANEL_RAISED)
        .corner_radius(10)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            for line in [summary.video.as_ref(), summary.audio.as_ref()]
                .into_iter()
                .flatten()
                .chain(std::iter::once(&summary.cuts))
            {
                status_line(ui, line);
            }
        });
}

fn status_line(ui: &mut egui::Ui, line: &Status) {
    ui.horizontal_top(|ui| {
        let (dot, _) = ui.allocate_exact_size(vec2(8.0, 16.0), egui::Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.5, line.color);
        ui.add(egui::Label::new(RichText::new(&line.text).color(theme::TEXT)).wrap());
    });
}

/// Progress while exporting, the saved file after, the buttons otherwise.
fn footer(ui: &mut egui::Ui, editor: &mut Editor, ready: bool, actions: &mut Vec<EditorAction>) {
    if editor.is_exporting() {
        ui.horizontal(|ui| {
            ui.add(
                egui::ProgressBar::new(editor.export_fraction())
                    .desired_width(WIDTH - 110.0)
                    .desired_height(8.0)
                    .corner_radius(4.0)
                    .show_percentage(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, Kind::Secondary, None, "Cancel").clicked() {
                    actions.push(EditorAction::Cancel);
                }
            });
        });
        ui.ctx().request_repaint();
        return;
    }
    if let Some(result) = &editor.result {
        match result {
            Ok(done) => saved(ui, done, actions),
            Err(error) => {
                ui.add(egui::Label::new(RichText::new(error).color(theme::DANGER)).wrap());
            }
        }
    }
    let row = vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        let choosing = editor.choosing_path();
        if button_enabled(
            ui,
            Kind::Primary,
            Some(Icon::Export),
            "Export",
            ready && !choosing,
        )
        .clicked()
        {
            actions.push(EditorAction::Export);
        }
        if button(ui, Kind::Ghost, None, "Close").clicked() {
            editor.export_open = false;
        }
    });
}

fn saved(ui: &mut egui::Ui, done: &::export::ExportResult, actions: &mut Vec<EditorAction>) {
    let Some(first) = done.outputs.first() else {
        return;
    };
    let name = match done.outputs.len() {
        1 => first
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        count => format!("{count} files"),
    };
    let mut details: Vec<String> = done
        .outputs
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    if let Some(encoder) = done.video_encoder {
        details.push(format!("Video encoded by {}", encoder_name(encoder)));
    }
    if done.left_out_subtitles > 0 {
        details.push(format!(
            "{} subtitle track(s) left out: the format can't hold them",
            done.left_out_subtitles
        ));
    }
    ui.horizontal(|ui| {
        ui.add(
            egui::Label::new(RichText::new(format!("Saved {name}")).color(theme::SUCCESS))
                .truncate(),
        )
        .on_hover_text(details.join("\n"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, Kind::Ghost, Some(Icon::Folder), "Show").clicked() {
                actions.push(EditorAction::ShowInFolder(first.clone()));
            }
            if button(ui, Kind::Ghost, Some(Icon::Play), "Open").clicked() {
                actions.push(EditorAction::Open(first.clone()));
            }
        });
    });
    if done.left_out_subtitles > 0 {
        ui.label(
            RichText::new("Subtitles were left out: this format can't hold them.")
                .size(12.5)
                .color(theme::keyframe()),
        );
    }
}

/// Which hardware an FFmpeg encoder runs on, for people.
fn encoder_name(encoder: &str) -> String {
    let on = if encoder.ends_with("_nvenc") {
        "the NVIDIA GPU"
    } else if encoder.ends_with("_qsv") {
        "the Intel GPU"
    } else if encoder.ends_with("_amf") {
        "the AMD GPU"
    } else {
        "the CPU"
    };
    format!("{on} ({encoder})")
}

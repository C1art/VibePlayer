use std::path::PathBuf;

use cut::{ClockPrecision, ClockTime, Ticks, Timebase, VideoQuality};
use eframe::egui::{self, Align, Layout, Rect, RichText, pos2, vec2};
use playback::SeekMode;

use super::audio_card::SLIDER_ROW_HEIGHT;
use super::export::CutView;
use super::status::status;
use super::timeline::Timeline;
use super::{Editor, Tool};
use crate::icons::Icon;
use crate::theme;
use crate::widgets::{self, Kind, Segment, badge, button, chip, icon_button, menu_pill};

const PADDING: egui::Vec2 = vec2(22.0, 14.0);
const ROW_GAP: f32 = 10.0;
const CARD_MARGIN: egui::Vec2 = vec2(14.0, 10.0);
/// Three rows of tool controls.
const TOOL_HEIGHT: f32 = 3.0 * 28.0 + 2.0 * 8.0;
/// Narrower than this, the audio sliders go two to a row.
const AUDIO_ONE_ROW_WIDTH: f32 = 470.0;

/// The panel's height in a window `width` points wide: taller when narrow, so the audio
/// sliders have room.
pub fn height(width: f32) -> f32 {
    2.0 * PADDING.y + 58.0 + 34.0 + card_height(width) + 2.0 * CARD_MARGIN.y + 30.0 + 3.0 * ROW_GAP
}

/// The tool card's inner height: its tabs and the tallest tool.
fn card_height(width: f32) -> f32 {
    28.0 + 8.0 + TOOL_HEIGHT + extra_slider_rows(width) as f32 * (SLIDER_ROW_HEIGHT + 6.0)
}

fn extra_slider_rows(width: f32) -> usize {
    let audio = width - 2.0 * PADDING.x - 2.0 * CARD_MARGIN.x;
    usize::from(audio < AUDIO_ONE_ROW_WIDTH)
}

#[derive(Clone, Debug, PartialEq)]
pub enum EditorAction {
    Close,
    OpenFile,
    ToggleSettings,
    TogglePlay,
    Seek(Ticks, SeekMode),
    StepBack,
    StepForward,
    StartToKeyframe {
        forward: bool,
    },
    /// Split at the playhead.
    Split,
    /// Keep or drop the piece under the playhead.
    TogglePiece,
    PreviewSelection,
    AudioChanged,
    PreferencesChanged,
    Undo,
    Redo,
    Export,
    Cancel,
    Open(PathBuf),
    ShowInFolder(PathBuf),
}

pub(super) fn clock(ticks: Ticks) -> String {
    ClockTime::new(ticks, Timebase::MICROS, ClockPrecision::Millis).to_string()
}

pub(super) fn seconds(ticks: Ticks) -> f64 {
    ticks.display_seconds(Timebase::MICROS)
}

pub fn show(
    ui: &mut egui::Ui,
    area: Rect,
    editor: &mut Editor,
    position: Ticks,
    playing: bool,
) -> Vec<EditorAction> {
    let rect = Rect::from_min_max(
        pos2(area.left(), area.bottom() - height(area.width())),
        area.max,
    );
    ui.painter().rect_filled(rect, 0.0, theme::PANEL);
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0, theme::BORDER),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(PADDING)));
    let ui = &mut child;
    ui.spacing_mut().item_spacing = vec2(8.0, ROW_GAP);
    let mut actions = Vec::new();

    let plans = editor.plans();
    let cuts = match &plans {
        Some(Ok(plans)) => editor.cut_views(plans),
        _ => Vec::new(),
    };
    timeline(ui, editor, position, &cuts, &mut actions);
    transport(ui, editor, position, playing, &mut actions);
    let card_height = card_height(area.width());
    let slider_rows = 1 + extra_slider_rows(area.width());
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(
            CARD_MARGIN.x as i8,
            CARD_MARGIN.y as i8,
        ))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(card_height);
            ui.spacing_mut().item_spacing.y = 8.0;
            tabs(ui, editor);
            match editor.tool {
                Tool::Trim => super::trim_card::show(ui, editor, position, &mut actions),
                Tool::Crop => super::tool_cards::crop(ui, editor),
                Tool::Speed => super::tool_cards::speed(ui, editor),
                Tool::Audio => super::audio_card::show(ui, editor, slider_rows, &mut actions),
            }
        });
    footer(ui, editor, plans.as_ref(), &cuts, &mut actions);
    actions
}

fn timeline(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    position: Ticks,
    cuts: &[CutView],
    actions: &mut Vec<EditorAction>,
) {
    let keyframes: Vec<Ticks> = editor.keyframe_positions().collect();
    let pieces = editor.pieces();
    let splits = editor.splits();
    let input = Timeline {
        duration: editor.duration(),
        position,
        start: editor.start(),
        end: editor.end(),
        pieces: &pieces,
        splits: &splits,
        selected_split: editor.selected_split(),
        cuts,
        keyframes: &keyframes,
        waveform: editor.waveform(),
    }
    .show(ui);
    if let Some(selected) = input.select_split {
        editor.select_split(selected);
    }
    if let Some(start) = input.start {
        editor.set_start(start);
        actions.push(EditorAction::Seek(editor.start(), SeekMode::Keyframe));
    }
    if let Some(end) = input.end {
        editor.set_end(end);
        actions.push(EditorAction::Seek(end, SeekMode::Keyframe));
    }
    if let Some((from, to)) = input.move_split {
        editor.move_split(from, to);
        actions.push(EditorAction::Seek(to, SeekMode::Keyframe));
    }
    if let Some(split) = input.remove_split {
        editor.remove_split(split);
    }
    if let Some(at) = input.toggle_piece {
        editor.toggle_piece(at);
    }
    if let Some(at) = input.scrub {
        actions.push(EditorAction::Seek(at, SeekMode::Keyframe));
    }
    if let Some(at) = input.seek {
        actions.push(EditorAction::Seek(at, SeekMode::Exact));
    }
}

/// Playback on the left; previewing, opening and leaving on the right.
fn transport(
    ui: &mut egui::Ui,
    editor: &Editor,
    position: Ticks,
    playing: bool,
    actions: &mut Vec<EditorAction>,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let play = if playing { Icon::Pause } else { Icon::Play };
        if icon_button(ui, play, 34.0, "Play / pause (Space)").clicked() {
            actions.push(EditorAction::TogglePlay);
        }
        if !editor.is_audio_only() {
            if icon_button(ui, Icon::StepBack, 30.0, "Previous frame (,)").clicked() {
                actions.push(EditorAction::StepBack);
            }
            if icon_button(ui, Icon::StepForward, 30.0, "Next frame (.)").clicked() {
                actions.push(EditorAction::StepForward);
            }
        }
        ui.add_space(6.0);
        ui.add_enabled_ui(editor.can_undo(), |ui| {
            if icon_button(ui, Icon::Undo, 30.0, "Undo (Ctrl + Z)").clicked() {
                actions.push(EditorAction::Undo);
            }
        });
        ui.add_enabled_ui(editor.can_redo(), |ui| {
            if icon_button(ui, Icon::Redo, 30.0, "Redo (Ctrl + Y)").clicked() {
                actions.push(EditorAction::Redo);
            }
        });
        ui.add_space(6.0);
        chip(ui, &clock(position));
        ui.label(
            RichText::new(format!("/ {}", clock(editor.duration())))
                .size(12.5)
                .color(theme::TEXT_DIM),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Close, 30.0, "Back to the player (E)").clicked() {
                actions.push(EditorAction::Close);
            }
            if icon_button(ui, Icon::Settings, 30.0, "Settings (Ctrl + ,)").clicked() {
                actions.push(EditorAction::ToggleSettings);
            }
            if icon_button(ui, Icon::Folder, 30.0, "Open another file (Ctrl + O)").clicked() {
                actions.push(EditorAction::OpenFile);
            }
            ui.add_space(8.0);
            if button(ui, Kind::Secondary, Some(Icon::Play), "Preview")
                .on_hover_text("Play the kept pieces as they will be saved")
                .clicked()
            {
                actions.push(EditorAction::PreviewSelection);
            }
            let busy = match (editor.keyframes_complete(), editor.waveform_complete()) {
                (false, _) => Some("Finding keyframes…"),
                (true, false) => Some("Reading audio…"),
                (true, true) => None,
            };
            if let Some(busy) = busy {
                ui.add_space(8.0);
                ui.label(RichText::new(busy).size(12.0).color(theme::TEXT_DIM));
            }
        });
    });
}

/// The tool tabs, a dot on each that changes the export, and a note on the right.
fn tabs(ui: &mut egui::Ui, editor: &mut Editor) {
    let mut tools = vec![Tool::Trim];
    if editor.frame_size().is_some() {
        tools.push(Tool::Crop);
    }
    tools.extend([Tool::Speed, Tool::Audio]);
    let segments: Vec<Segment<'_>> = tools
        .iter()
        .map(|&tool| match tool {
            Tool::Trim => Segment {
                label: "Trim",
                tooltip: "Start, end and pieces",
                marked: editor.trimmed(),
            },
            Tool::Crop => Segment {
                label: "Crop",
                tooltip: "Keep part of the picture",
                marked: editor.any_kept(|edits| edits.crop.is_some()),
            },
            Tool::Speed => Segment {
                label: "Speed",
                tooltip: "Speed the clip up or slow it down",
                marked: editor.any_kept(|edits| edits.speed != media::Speed::NORMAL),
            },
            Tool::Audio => Segment {
                label: "Audio",
                tooltip: "Volume, EQ and tracks",
                marked: editor.any_kept(super::PieceEdits::changes_audio)
                    || !editor.track_changes().is_none(),
            },
        })
        .collect();
    let picked = tools
        .iter()
        .position(|&tool| tool == editor.tool)
        .unwrap_or(0);
    ui.horizontal(|ui| {
        if let Some(index) = widgets::segmented(ui, &segments, picked) {
            editor.tool = tools[index];
        }
        // Which piece the tool edits, when there are several.
        let piece = editor
            .piece_number()
            .map(|(number, count)| format!("Piece {number} of {count}"));
        let note = match (editor.tool, piece) {
            (Tool::Trim, _) => Some((length_note(editor), theme::TEXT_DIM)),
            (Tool::Audio, piece) => {
                let (note, color) = super::audio_card::note(editor);
                let note = match piece {
                    Some(piece) => format!("{piece} · {note}"),
                    None => note.to_owned(),
                };
                Some((note, color))
            }
            (Tool::Crop | Tool::Speed, piece) => piece.map(|piece| (piece, theme::TEXT_DIM)),
        };
        if let Some((note, color)) = note {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(note).size(12.0).color(color)).truncate());
            });
        }
    });
}

/// How long the export will be, and in how many pieces.
fn length_note(editor: &Editor) -> String {
    let kept = editor.kept_ranges();
    let length = clock(editor.output_length());
    match kept.len() {
        0 | 1 => format!("Length {length}"),
        count => format!("{count} pieces · Length {length}"),
    }
}

fn footer(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    plans: Option<&super::export::Plans>,
    cuts: &[CutView],
    actions: &mut Vec<EditorAction>,
) {
    let status = status(editor, plans, cuts);
    let ready = plans.is_some_and(Result::is_ok);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        export_area(ui, editor, ready, actions);
        show_result(ui, editor, actions);
        if editor.reencodes() && !editor.is_exporting() && !editor.is_audio_only() {
            quality_picker(ui, editor, actions);
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if editor.reencodes() {
                badge(ui, "Re-encode", theme::smart());
            } else if cuts.iter().any(|cut| cut.reencoded_until.is_some()) {
                badge(ui, "Smart cut", theme::smart());
            } else {
                badge(ui, "Lossless", theme::SUCCESS);
            }
            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, status.color);
            ui.add(egui::Label::new(RichText::new(&status.text).color(theme::TEXT)).truncate());
        });
    });
}

/// How good the re-encoded video looks against how big its file is.
fn quality_picker(ui: &mut egui::Ui, editor: &mut Editor, actions: &mut Vec<EditorAction>) {
    let response = menu_pill(
        ui,
        &format!("Quality: {}", editor.quality.label()),
        "How the re-encoded video trades picture quality for file size",
    );
    egui::Popup::menu(&response).show(|ui| {
        ui.set_min_width(150.0);
        for quality in VideoQuality::ALL {
            if ui
                .selectable_label(editor.quality == quality, quality.label())
                .clicked()
                && editor.quality != quality
            {
                editor.quality = quality;
                editor.result = None;
                actions.push(EditorAction::PreferencesChanged);
            }
        }
    });
}

fn export_area(ui: &mut egui::Ui, editor: &Editor, ready: bool, actions: &mut Vec<EditorAction>) {
    if editor.is_exporting() {
        if button(ui, Kind::Secondary, None, "Cancel").clicked() {
            actions.push(EditorAction::Cancel);
        }
        ui.add(
            egui::ProgressBar::new(editor.export_fraction())
                .desired_width(200.0)
                .desired_height(8.0)
                .corner_radius(4.0),
        );
        ui.ctx().request_repaint();
        return;
    }
    if widgets::button_enabled(ui, Kind::Primary, Some(Icon::Scissors), "Export", ready).clicked() {
        actions.push(EditorAction::Export);
    }
}

/// The outcome of the last export, laid out right to left.
fn show_result(ui: &mut egui::Ui, editor: &Editor, actions: &mut Vec<EditorAction>) {
    match &editor.result {
        Some(Ok(result)) => {
            let Some(first) = result.outputs.first() else {
                return;
            };
            if button(ui, Kind::Ghost, Some(Icon::Folder), "Show").clicked() {
                actions.push(EditorAction::ShowInFolder(first.clone()));
            }
            if button(ui, Kind::Ghost, Some(Icon::Play), "Open").clicked() {
                actions.push(EditorAction::Open(first.clone()));
            }
            let saved = match result.outputs.len() {
                1 => first
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                count => format!("{count} files"),
            };
            let mut details: Vec<String> = result
                .outputs
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            if let Some(encoder) = result.video_encoder {
                details.push(format!("Video encoded by {}", encoder_name(encoder)));
            }
            ui.label(RichText::new(format!("Saved {saved}")).color(theme::SUCCESS))
                .on_hover_text(details.join("\n"));
        }
        Some(Err(error)) => {
            ui.label(RichText::new(error).color(theme::DANGER));
        }
        None => {}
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

/// One row of a tool's controls, vertically centered.
pub(super) fn row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 28.0),
        Layout::left_to_right(Align::Center),
        add,
    )
    .inner
}

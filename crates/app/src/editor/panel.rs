//! The editor's screen: the header, the inspector, the toolbar and timeline, and the export
//! window, laid out around the picture.

use std::path::PathBuf;

use cut::{ClockPrecision, ClockTime, Ticks, Timebase};
use eframe::egui::{self, Rect, Stroke};
use playback::SeekMode;

use super::Editor;
use super::export::CutView;
use super::layout::layout;
use super::timeline::Timeline;
use crate::theme;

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
    /// Put the start or end at the playhead.
    SetPoint {
        start: bool,
    },
    /// Split at the playhead.
    Split,
    /// Keep or drop the piece under the playhead.
    TogglePiece,
    TogglePreviewMode,
    AudioChanged,
    PreferencesChanged,
    StartOver,
    Undo,
    Redo,
    Snapshot,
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
    let layout = layout(area);
    let painter = ui.painter();
    for rect in [layout.header, layout.inspector, layout.bottom] {
        painter.rect_filled(rect, 0.0, theme::PANEL);
    }
    let border = Stroke::new(1.0, theme::BORDER);
    painter.hline(layout.header.x_range(), layout.header.bottom(), border);
    painter.vline(layout.inspector.left(), layout.inspector.y_range(), border);
    painter.hline(layout.bottom.x_range(), layout.bottom.top(), border);

    let mut actions = Vec::new();
    super::toolbar::header(ui, layout.header, editor, &mut actions);
    super::inspector::show(ui, layout.inspector, editor, position, &mut actions);
    let plans = editor.plans();
    let cuts = match &plans {
        Some(Ok(plans)) => editor.cut_views(plans),
        _ => Vec::new(),
    };
    let summary = super::summary::summary(editor, plans.as_ref(), &cuts);
    let (toolbar, timeline_area) = super::toolbar::split_bottom(layout.bottom);
    super::toolbar::show(
        ui,
        toolbar,
        editor,
        position,
        playing,
        &summary,
        &mut actions,
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(timeline_area));
    timeline(&mut child, editor, position, &cuts, &mut actions);
    if editor.export_open {
        let ready = plans.as_ref().is_some_and(Result::is_ok);
        super::export_dialog::show(ui.ctx(), editor, &summary, ready, &mut actions);
    }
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

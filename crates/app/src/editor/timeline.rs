use cut::{Piece, Ticks};
use eframe::egui::{self, Color32, CornerRadius, FontId, Rect, Sense, Stroke, pos2, vec2};
use media::Speed;

use super::PieceEdits;
use super::export::CutView;
use crate::theme;

/// What the user did on the timeline.
#[derive(Default)]
pub struct TimelineInput {
    pub start: Option<Ticks>,
    pub end: Option<Ticks>,
    pub seek: Option<Ticks>,
    pub scrub: Option<Ticks>,
    /// A split dragged from the first time to the second.
    pub move_split: Option<(Ticks, Ticks)>,
    pub remove_split: Option<Ticks>,
    /// A split clicked, or `Some(None)` when the click was elsewhere.
    pub select_split: Option<Option<Ticks>>,
    /// Keep or drop the piece containing this time.
    pub toggle_piece: Option<Ticks>,
}

pub struct Timeline<'a> {
    pub duration: Ticks,
    pub position: Ticks,
    pub start: Ticks,
    pub end: Ticks,
    pub pieces: &'a [Piece<PieceEdits>],
    pub splits: &'a [Ticks],
    pub selected_split: Option<Ticks>,
    /// Where each kept stretch really starts.
    pub cuts: &'a [CutView],
    pub keyframes: &'a [Ticks],
    /// Peak loudness per equal slice of the file.
    pub waveform: &'a [f32],
}

const HEIGHT: f32 = 58.0;

impl Timeline<'_> {
    pub fn show(&self, ui: &mut egui::Ui) -> TimelineInput {
        let (rect, background) =
            ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::click_and_drag());
        let duration = self.duration.0.max(1);
        let x_of = |t: Ticks| {
            rect.left() + rect.width() * (t.0.clamp(0, duration) as f32 / duration as f32)
        };
        let time_at = |x: f32| {
            let fraction = ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            Ticks((fraction as f64 * duration as f64) as i64)
        };
        let painter = ui.painter().clone();
        let track = Rect::from_min_max(
            pos2(rect.left(), rect.top() + 6.0),
            pos2(rect.right(), rect.bottom() - 14.0),
        );
        painter.rect_filled(track, CornerRadius::same(8), theme::PANEL_RAISED);
        paint_waveform(&painter, track.shrink2(vec2(2.0, 3.0)), self.waveform);
        let span = |from: Ticks, to: Ticks| {
            Rect::from_x_y_ranges(x_of(from.min(to))..=x_of(from.max(to)), track.y_range())
        };
        for piece in self.pieces {
            let area = span(piece.start, piece.end);
            if piece.kept {
                painter.rect_filled(area, 0.0, theme::accent().gamma_multiply(0.30));
            } else {
                paint_dropped(&painter, area);
            }
        }
        for cut in self.cuts {
            if cut.start != cut.requested {
                painter.rect_filled(
                    span(cut.start, cut.requested),
                    0.0,
                    theme::keyframe().gamma_multiply(0.30),
                );
                let x = x_of(cut.start);
                painter.line_segment(
                    [pos2(x, track.top()), pos2(x, track.bottom())],
                    Stroke::new(2.0, theme::keyframe()),
                );
            }
            if let Some(until) = cut.reencoded_until {
                painter.rect_filled(
                    span(cut.start, until),
                    0.0,
                    theme::smart().gamma_multiply(0.35),
                );
            }
        }
        painter.rect_stroke(
            span(self.start, self.end),
            CornerRadius::same(6),
            Stroke::new(2.0, theme::accent()),
            egui::StrokeKind::Inside,
        );
        if self.pieces.len() > 1 {
            for piece in self.pieces {
                paint_marks(&painter, span(piece.start, piece.end), &piece.edits);
            }
            // The piece the tools edit.
            if let Some(piece) = self
                .pieces
                .iter()
                .find(|piece| piece.start <= self.position && self.position < piece.end)
            {
                painter.rect_stroke(
                    span(piece.start, piece.end).shrink(1.0),
                    CornerRadius::same(4),
                    Stroke::new(1.5, theme::TEXT.gamma_multiply(0.85)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        self.paint_keyframes(&painter, rect, &x_of);

        let mut input = TimelineInput::default();
        if self.pieces.len() > 1 {
            for piece in self.pieces {
                if piece_switch(ui, span(piece.start, piece.end), piece.kept) {
                    input.toggle_piece = Some(piece.start);
                }
            }
        }
        let mut dragged_split = None;
        for (index, &split) in self.splits.iter().enumerate() {
            let selected = self.selected_split == Some(split);
            let response = split_grip(ui, track, x_of(split), index, selected);
            if let Some(pointer) = response.interact_pointer_pos()
                && response.dragged()
            {
                let to = time_at(pointer.x);
                input.move_split = Some((split, to));
                input.select_split = Some(Some(split));
                dragged_split = Some(split);
            }
            if response.clicked() || response.drag_stopped() {
                input.seek = Some(split);
                input.select_split = Some(Some(split));
            }
            if response.double_clicked() {
                input.remove_split = Some(split);
            }
            response.context_menu(|ui| {
                if ui.button("Remove split").clicked() {
                    input.remove_split = Some(split);
                    ui.close();
                }
            });
        }
        let start_handle = handle(ui, track, x_of(self.start), "start handle");
        let end_handle = handle(ui, track, x_of(self.end), "end handle");
        if let Some(pointer) = start_handle.interact_pointer_pos()
            && start_handle.dragged()
        {
            input.start = Some(time_at(pointer.x).min(self.end - Ticks(1)));
        }
        if let Some(pointer) = end_handle.interact_pointer_pos()
            && end_handle.dragged()
        {
            input.end = Some(time_at(pointer.x).max(self.start + Ticks(1)));
        }
        if start_handle.drag_stopped() {
            input.seek = Some(self.start);
        }
        if end_handle.drag_stopped() {
            input.seek = Some(self.end);
        }
        if let Some(pointer) = background.interact_pointer_pos() {
            if background.dragged() {
                input.scrub = Some(time_at(pointer.x));
            }
            if background.clicked() || background.drag_stopped() {
                input.seek = Some(time_at(pointer.x));
                input.select_split = Some(None);
            }
        }
        // While dragging, the playhead follows the pointer: the player's position jumps
        // between keyframes as the drag seeks to them, and would flicker under the mouse.
        let dragged_to = background
            .interact_pointer_pos()
            .filter(|_| background.dragged())
            .map(|pointer| time_at(pointer.x));
        let shown = dragged_to
            .or(dragged_split)
            .or(input.start)
            .or(input.end)
            .unwrap_or(self.position);
        let x = x_of(shown);
        painter.line_segment(
            [pos2(x, track.top() - 4.0), pos2(x, track.bottom() + 4.0)],
            Stroke::new(2.0, theme::TEXT),
        );
        painter.circle_filled(pos2(x, track.top() - 4.0), 4.0, theme::TEXT);
        input
    }

    /// Small ticks under the track, thinned so dense keyframes don't turn into a solid bar.
    fn paint_keyframes(&self, painter: &egui::Painter, rect: Rect, x_of: &impl Fn(Ticks) -> f32) {
        let top = rect.bottom() - 11.0;
        let mut last_x = f32::NEG_INFINITY;
        for &keyframe in self.keyframes {
            let x = x_of(keyframe);
            if x - last_x < 3.0 {
                continue;
            }
            last_x = x;
            painter.line_segment(
                [pos2(x, top), pos2(x, top + 7.0)],
                Stroke::new(1.5, theme::keyframe().gamma_multiply(0.75)),
            );
        }
    }
}

/// A dropped piece: darkened and struck through with diagonal lines.
fn paint_dropped(painter: &egui::Painter, area: Rect) {
    painter.rect_filled(area, 0.0, Color32::from_black_alpha(120));
    let clipped = painter.with_clip_rect(area);
    let stroke = Stroke::new(1.0, Color32::from_white_alpha(22));
    let step = 9.0;
    let mut x = area.left() - area.height();
    while x < area.right() {
        clipped.line_segment(
            [pos2(x, area.bottom()), pos2(x + area.height(), area.top())],
            stroke,
        );
        x += step;
    }
}

/// A round switch at the top of a piece, a tick when kept and a cross when dropped. Returns
/// whether it was clicked. Too narrow a piece has none; the shortcut still works.
fn piece_switch(ui: &mut egui::Ui, piece: Rect, kept: bool) -> bool {
    let radius = 8.0;
    let center = pos2(piece.center().x, piece.top() + radius + 3.0);
    let rect = Rect::from_center_size(center, vec2(2.0 * radius, 2.0 * radius));
    if piece.width() < 2.0 * radius + 8.0 {
        return false;
    }
    let response = ui
        .interact(
            rect,
            ui.scope_id().with(("piece switch", center.x as i32)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if kept {
            "Kept: click to drop this piece (D)"
        } else {
            "Dropped: click to keep this piece (D)"
        });
    let painter = ui.painter();
    let (fill, mark) = match (kept, response.hovered()) {
        (true, false) => (theme::accent(), theme::on_accent()),
        (true, true) => (theme::TEXT, theme::PANEL),
        (false, false) => (theme::HOVER, theme::TEXT_DIM),
        (false, true) => (theme::TEXT, theme::PANEL),
    };
    painter.circle_filled(center, radius, fill);
    let stroke = Stroke::new(1.6, mark);
    let s = radius * 0.45;
    if kept {
        painter.line_segment(
            [center + vec2(-s, 0.0), center + vec2(-s * 0.3, s * 0.7)],
            stroke,
        );
        painter.line_segment(
            [center + vec2(-s * 0.3, s * 0.7), center + vec2(s, -s * 0.6)],
            stroke,
        );
    } else {
        painter.line_segment([center + vec2(-s, -s), center + vec2(s, s)], stroke);
        painter.line_segment([center + vec2(-s, s), center + vec2(s, -s)], stroke);
    }
    response.clicked()
}

/// Small labels at the foot of a piece for what is done to it, when they fit.
fn paint_marks(painter: &egui::Painter, piece: Rect, edits: &PieceEdits) {
    let mut marks = Vec::new();
    if edits.crop.is_some() {
        marks.push("Crop".to_owned());
    }
    if edits.speed != Speed::NORMAL {
        marks.push(format!("{}×", crate::controls::format_speed(edits.speed)));
    }
    if edits.changes_audio() {
        marks.push("Audio".to_owned());
    }
    if marks.is_empty() {
        return;
    }
    let galley = painter.layout_no_wrap(marks.join(" · "), FontId::proportional(10.5), theme::TEXT);
    let padding = 5.0;
    if galley.size().x + 2.0 * padding > piece.width() {
        return;
    }
    let at = pos2(
        piece.left() + padding,
        piece.bottom() - galley.size().y - 3.0,
    );
    painter.rect_filled(
        Rect::from_min_size(at, galley.size()).expand2(vec2(3.0, 1.0)),
        CornerRadius::same(3),
        Color32::from_black_alpha(140),
    );
    painter.galley(at, galley, theme::TEXT);
}

/// A thin bar across the track where the clip is split; the selected one in the accent color.
fn split_grip(
    ui: &mut egui::Ui,
    track: Rect,
    x: f32,
    index: usize,
    selected: bool,
) -> egui::Response {
    let rect = Rect::from_center_size(pos2(x, track.center().y), vec2(10.0, track.height() + 8.0));
    let response = ui
        .interact(
            rect,
            ui.scope_id().with(("split", index)),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Split: drag to move; double-click, right-click or Delete to remove");
    let active = response.hovered() || response.dragged();
    let bar = Rect::from_center_size(
        rect.center(),
        vec2(if active { 5.0 } else { 3.0 }, track.height() + 4.0),
    );
    let color = if selected {
        theme::accent()
    } else if active {
        theme::TEXT
    } else {
        theme::TEXT.gamma_multiply(0.8)
    };
    ui.painter().rect_filled(bar, CornerRadius::same(2), color);
    response
}

/// One mirrored bar per pixel column, scaled to the loudest moment. The square root keeps
/// quiet passages visible next to loud ones.
fn paint_waveform(painter: &egui::Painter, area: Rect, peaks: &[f32]) {
    let loudest = peaks.iter().copied().fold(0.0f32, f32::max);
    if peaks.is_empty() || loudest <= 0.0 {
        return;
    }
    let columns = area.width().max(1.0) as usize;
    let half = area.height() / 2.0;
    // Solid quads in one mesh: hairlines at fractional positions shimmer into a moiré.
    let mut mesh = egui::Mesh::default();
    for column in 0..columns {
        let from = column * peaks.len() / columns;
        let to = ((column + 1) * peaks.len() / columns)
            .max(from + 1)
            .min(peaks.len());
        let peak = peaks[from..to].iter().copied().fold(0.0f32, f32::max);
        let height = ((peak / loudest).sqrt() * half).max(0.5);
        let x = area.left() + column as f32;
        mesh.add_colored_rect(
            Rect::from_min_max(
                pos2(x, area.center().y - height),
                pos2(x + 1.0, area.center().y + height),
            ),
            Color32::from_white_alpha(56),
        );
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn handle(ui: &mut egui::Ui, track: Rect, x: f32, name: &str) -> egui::Response {
    let rect = Rect::from_center_size(pos2(x, track.center().y), vec2(16.0, track.height() + 8.0));
    let response = ui
        .interact(rect, ui.scope_id().with(name), Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let active = response.hovered() || response.dragged();
    let grip = Rect::from_center_size(
        rect.center(),
        vec2(if active { 9.0 } else { 7.0 }, track.height() + 6.0),
    );
    let painter = ui.painter();
    painter.rect_filled(
        grip,
        CornerRadius::same(4),
        if active {
            theme::TEXT
        } else {
            theme::accent_soft()
        },
    );
    for dy in [-5.0, 0.0, 5.0] {
        painter.line_segment(
            [
                pos2(grip.center().x - 1.5, grip.center().y + dy),
                pos2(grip.center().x + 1.5, grip.center().y + dy),
            ],
            Stroke::new(1.0, Color32::from_black_alpha(170)),
        );
    }
    response
}

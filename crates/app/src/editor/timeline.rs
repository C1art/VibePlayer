use cut::{Piece, Ticks};
use eframe::egui::{self, Color32, CornerRadius, FontId, Rect, Sense, Stroke, pos2, vec2};
use media::Speed;

use super::PieceEdits;
use super::export::CutView;
use super::timeline_paint::{paint_dropped, paint_number, paint_ruler, paint_waveform};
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

use super::timeline_paint::RULER;

impl Timeline<'_> {
    pub fn show(&self, ui: &mut egui::Ui) -> TimelineInput {
        let size = vec2(ui.available_width(), ui.available_height().max(48.0));
        let (rect, background) = ui.allocate_exact_size(size, Sense::click_and_drag());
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
            pos2(rect.left(), rect.top() + RULER),
            pos2(rect.right(), rect.bottom() - 14.0),
        );
        paint_ruler(&painter, rect, duration, &x_of);
        painter.rect_filled(track, CornerRadius::same(8), style::PANEL_RAISED);
        let span = |from: Ticks, to: Ticks| {
            Rect::from_x_y_ranges(x_of(from.min(to))..=x_of(from.max(to)), track.y_range())
        };
        // Each piece a block of its own, a small gap at every split.
        let several = self.pieces.len() > 1;
        for (index, piece) in self.pieces.iter().enumerate() {
            let mut area = span(piece.start, piece.end);
            if index > 0 {
                area.min.x += 2.0;
            }
            if index + 1 < self.pieces.len() {
                area.max.x -= 2.0;
            }
            if area.width() < 1.0 {
                continue;
            }
            if piece.kept {
                painter.rect_filled(
                    area,
                    CornerRadius::same(6),
                    style::accent().gamma_multiply(0.28),
                );
                paint_waveform(&painter, area.shrink2(vec2(1.0, 4.0)), self.waveform, &x_of);
            } else {
                paint_dropped(&painter, area);
            }
            if several {
                paint_number(&painter, area, index + 1);
            }
        }
        // Outside the start and end: dimmed, as it isn't exported.
        for outside in [
            span(Ticks::ZERO, self.start),
            span(self.end, Ticks(duration)),
        ] {
            if outside.width() > 0.5 {
                paint_waveform(
                    &painter,
                    outside.shrink2(vec2(0.0, 4.0)),
                    self.waveform,
                    &x_of,
                );
                painter.rect_filled(
                    outside,
                    CornerRadius::same(6),
                    Color32::from_black_alpha(110),
                );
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
            Stroke::new(2.0, style::accent()),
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
                    Stroke::new(1.5, style::TEXT.gamma_multiply(0.85)),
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
            Stroke::new(2.0, style::TEXT),
        );
        painter.circle_filled(pos2(x, track.top() - 4.0), 4.0, style::TEXT);
        input
    }

    /// Small ticks under the track, thinned so dense keyframes don't turn into a solid bar.
    fn paint_keyframes(&self, painter: &egui::Painter, rect: Rect, x_of: &impl Fn(Ticks) -> f32) {
        let top = rect.bottom() - 11.0;
        let mut rest = self.keyframes;
        while let Some(&keyframe) = rest.first() {
            let x = x_of(keyframe);
            // A video of nothing but keyframes has hundreds of thousands: jump to the next shown.
            rest = &rest[rest.partition_point(|&k| x_of(k) - x < 3.0).max(1)..];
            painter.line_segment(
                [pos2(x, top), pos2(x, top + 7.0)],
                Stroke::new(1.5, theme::keyframe().gamma_multiply(0.75)),
            );
        }
    }
}

/// A round switch at the top of a piece, a tick when kept and a cross when dropped. Returns
/// whether it was clicked. Too narrow a piece has none; the shortcut still works.
fn piece_switch(ui: &mut egui::Ui, piece: Rect, kept: bool) -> bool {
    let radius = 8.0;
    let center = pos2(piece.right() - radius - 4.0, piece.top() + radius + 4.0);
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
            "In the export: click to leave this piece out (D)"
        } else {
            "Left out: click to bring this piece back (D)"
        });
    let painter = ui.painter();
    let (fill, mark) = match (kept, response.hovered()) {
        (true, false) => (style::accent(), style::on_accent()),
        (true, true) => (style::TEXT, style::PANEL),
        (false, false) => (style::HOVER, style::TEXT_DIM),
        (false, true) => (style::TEXT, style::PANEL),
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
    let galley = painter.layout_no_wrap(marks.join(" · "), FontId::proportional(10.5), style::TEXT);
    let padding = 5.0;
    if galley.size().x + 2.0 * padding > piece.width() {
        return;
    }
    let at = pos2(
        piece.left() + padding,
        piece.bottom() - galley.size().y - 3.0,
    );
    let label = Rect::from_min_size(at, galley.size());
    painter.rect_filled(
        label.expand2(vec2(3.0, 1.0)),
        CornerRadius::same(3),
        Color32::from_black_alpha(140),
    );
    crate::text::paint_centered(painter, label.center(), galley, style::TEXT);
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
        style::accent()
    } else if active {
        style::TEXT
    } else {
        style::TEXT.gamma_multiply(0.8)
    };
    ui.painter().rect_filled(bar, CornerRadius::same(2), color);
    response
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
            style::TEXT
        } else {
            style::accent_soft()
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

//! Painting the timeline's ruler, piece numbers, dropped pieces and waveform.

use cut::Ticks;
use eframe::egui::{self, Color32, CornerRadius, FontId, Rect, Stroke, pos2, vec2};

use crate::theme;

/// Room above the track for the time ruler.
pub(super) const RULER: f32 = 18.0;

/// Times along the top, about every 90 points, on round steps.
pub(super) fn paint_ruler(
    painter: &egui::Painter,
    rect: Rect,
    duration: i64,
    x_of: &impl Fn(Ticks) -> f32,
) {
    const STEPS_SECONDS: [i64; 12] = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];
    let seconds = duration as f64 / 1e6;
    let wanted = seconds * 90.0 / f64::from(rect.width().max(1.0));
    let step = STEPS_SECONDS
        .iter()
        .copied()
        .find(|&step| step as f64 >= wanted)
        .unwrap_or(7200);
    let mut at = 0;
    while (at as f64) <= seconds {
        let x = x_of(Ticks(at * 1_000_000));
        let label = if at >= 3600 {
            format!("{}:{:02}:{:02}", at / 3600, at / 60 % 60, at % 60)
        } else {
            format!("{}:{:02}", at / 60, at % 60)
        };
        painter.line_segment(
            [
                pos2(x, rect.top() + 12.0),
                pos2(x, rect.top() + RULER - 2.0),
            ],
            Stroke::new(1.0, theme::BORDER),
        );
        if x + 30.0 < rect.right() {
            painter.text(
                pos2(x + 3.0, rect.top()),
                egui::Align2::LEFT_TOP,
                label,
                FontId::proportional(10.5),
                theme::TEXT_DIM,
            );
        }
        at += step;
    }
}

/// The piece's number in its top-left corner, when it fits.
pub(super) fn paint_number(painter: &egui::Painter, piece: Rect, number: usize) {
    if piece.width() < 22.0 {
        return;
    }
    painter.text(
        piece.left_top() + vec2(6.0, 4.0),
        egui::Align2::LEFT_TOP,
        number.to_string(),
        FontId::proportional(11.0),
        theme::TEXT.gamma_multiply(0.8),
    );
}

/// A dropped piece: darkened and struck through with diagonal lines.
pub(super) fn paint_dropped(painter: &egui::Painter, area: Rect) {
    painter.rect_filled(area, CornerRadius::same(6), Color32::from_black_alpha(120));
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

/// One mirrored bar per pixel column of `area`, scaled to the loudest moment of the file
/// (`x_of` places the file's times). The square root keeps quiet passages visible next to
/// loud ones.
pub(super) fn paint_waveform(
    painter: &egui::Painter,
    area: Rect,
    peaks: &[f32],
    x_of: &impl Fn(Ticks) -> f32,
) {
    let loudest = peaks.iter().copied().fold(0.0f32, f32::max);
    if peaks.is_empty() || loudest <= 0.0 {
        return;
    }
    // The whole file's span on screen, so each column finds its slice of the peaks.
    let (file_left, file_right) = (x_of(Ticks::ZERO), x_of(Ticks(i64::MAX)));
    let file_width = (file_right - file_left).max(1.0);
    let half = area.height() / 2.0;
    // Solid quads in one mesh: hairlines at fractional positions shimmer into a moiré.
    let mut mesh = egui::Mesh::default();
    let first = area.left().floor() as i32;
    let last = area.right().ceil() as i32;
    for column in first..last {
        let fraction = |x: f32| ((x - file_left) / file_width).clamp(0.0, 1.0);
        let from = (fraction(column as f32) * peaks.len() as f32) as usize;
        let to = ((fraction(column as f32 + 1.0) * peaks.len() as f32) as usize)
            .max(from + 1)
            .min(peaks.len());
        if from >= peaks.len() {
            break;
        }
        let peak = peaks[from..to].iter().copied().fold(0.0f32, f32::max);
        let height = ((peak / loudest).sqrt() * half).max(0.5);
        let x = column as f32;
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

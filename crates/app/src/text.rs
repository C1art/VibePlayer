//! Text centered by what is visible, as `style` does on its controls: fonts differ in how much
//! room they leave above and below their letters.

use std::sync::Arc;

use eframe::egui::{Color32, Galley, Painter, Pos2, pos2};

/// Paints text with its capital letters in the middle of `center`.
pub fn paint_centered(painter: &Painter, center: Pos2, galley: Arc<Galley>, color: Color32) {
    let left = center.x - galley.size().x / 2.0;
    paint_from(painter, pos2(left, center.y), galley, color);
}

/// The same, starting at `start`.
pub fn paint_from(painter: &Painter, start: Pos2, galley: Arc<Galley>, color: Color32) {
    let top = start.y - middle_of_capitals(painter, &galley);
    painter.galley(pos2(start.x, top), galley, color);
}

/// Paints text with its visible shape in the middle of `center`, for figures in icons.
pub fn paint_shape_centered(painter: &Painter, center: Pos2, galley: Arc<Galley>, color: Color32) {
    let corner = center - galley.mesh_bounds.center().to_vec2();
    painter.galley(corner, galley, color);
}

/// Measured from the top of the line.
fn middle_of_capitals(painter: &Painter, galley: &Galley) -> f32 {
    let Some(section) = galley.job.sections.first() else {
        return galley.size().y / 2.0;
    };
    let font = section.format.font_id.clone();
    let capital = painter.layout_no_wrap("H".into(), font, Color32::PLACEHOLDER);
    let other_lines = galley.size().y - capital.size().y;
    capital.mesh_bounds.center().y + other_lines / 2.0
}

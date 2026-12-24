use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};

use crate::{text::paint_centered, theme};

const ROW_HEIGHT: f32 = 34.0;
const CAP_HEIGHT: f32 = 26.0;

/// What a shortcut does, and its keys drawn as on a keyboard at the right end of the row.
///
/// Keys that belong together are joined by `+`, and alternatives are separated by two spaces:
/// `Ctrl+Z  Ctrl+Y`. The arrow keys are `←`, `→`, `↑` and `↓`.
pub fn shortcut_row(ui: &mut Ui, what: &str, keys: &str) -> Response {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let font = FontId::proportional(14.0);
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        what,
        font,
        theme::TEXT,
    );
    // From the right edge inwards.
    let mut right = rect.right();
    for (index, combination) in keys
        .split("  ")
        .collect::<Vec<_>>()
        .iter()
        .rev()
        .enumerate()
    {
        if index > 0 {
            right -= 10.0;
        }
        for (index, key) in split_keys(combination).iter().rev().enumerate() {
            if index > 0 {
                let place = pos2(right - 7.0, rect.center().y);
                let font = FontId::proportional(13.0);
                ui.painter()
                    .text(place, Align2::CENTER_CENTER, "+", font, theme::TEXT_DIM);
                right -= 14.0;
            }
            right = paint_cap(ui, key, right, rect.center().y);
        }
    }
    response
}

fn split_keys(combination: &str) -> Vec<&str> {
    // The plus key itself.
    match combination.strip_suffix('+') {
        Some("") => vec!["+"],
        Some(rest) => {
            let mut keys = split_keys(rest.trim_end_matches('+'));
            keys.push("+");
            keys
        }
        None => combination.split('+').collect(),
    }
}

/// Returns the left edge of the key.
fn paint_cap(ui: &Ui, key: &str, right: f32, center_y: f32) -> f32 {
    let painter = ui.painter();
    let font = FontId::proportional(13.0);
    let galley = painter.layout_no_wrap(key.into(), font, Color32::PLACEHOLDER);
    let arrow = arrow_direction(key);
    let width = match arrow {
        Some(_) => CAP_HEIGHT,
        None => (galley.size().x + 18.0).max(CAP_HEIGHT),
    };
    let rect = Rect::from_min_max(
        pos2(right - width, center_y - CAP_HEIGHT / 2.0),
        pos2(right, center_y + CAP_HEIGHT / 2.0),
    );
    // A deeper edge below makes it look like a key.
    painter.rect_filled(rect.translate(vec2(0.0, 2.0)), 6.0, theme::BORDER);
    let stroke = Stroke::new(1.0, theme::BORDER);
    painter.rect(rect, 6.0, theme::PANEL_RAISED, stroke, StrokeKind::Inside);
    match arrow {
        Some(direction) => paint_arrow(painter, rect.center(), direction),
        None => paint_centered(painter, rect.center(), galley, theme::TEXT),
    }
    rect.left()
}

fn arrow_direction(key: &str) -> Option<Vec2> {
    match key {
        "←" => Some(Vec2::LEFT),
        "→" => Some(Vec2::RIGHT),
        "↑" => Some(Vec2::UP),
        "↓" => Some(Vec2::DOWN),
        _ => None,
    }
}

/// Drawn, because not every font has arrows that look right.
fn paint_arrow(painter: &Painter, center: Pos2, direction: Vec2) {
    let stroke = Stroke::new(1.5, theme::TEXT);
    let tip = center + direction * 5.0;
    painter.line_segment([center - direction * 5.0, tip], stroke);
    for side in [direction.rot90(), -direction.rot90()] {
        painter.line_segment([tip, tip + (side - direction) * 3.5], stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plus_key_is_not_taken_for_a_separator() {
        assert_eq!(split_keys("Ctrl+Shift+I"), ["Ctrl", "Shift", "I"]);
        assert_eq!(split_keys("+"), ["+"]);
        assert_eq!(split_keys("Ctrl++"), ["Ctrl", "+"]);
    }
}

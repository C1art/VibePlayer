//! The crop drawn over the video: outside it is shaded, its edges and corners drag and its
//! inside moves it.

use cut::{Crop, MIN_CROP_SIDE};
use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, Stroke, Vec2, pos2, vec2};

use super::Editor;

/// A drag in progress: which part was grabbed, and the rectangle so far in picture pixels,
/// unrounded so slow drags don't stall on rounding.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    grab: Grab,
    rect: Rect,
}

/// The side grabbed on each axis: -1 left or top, 1 right or bottom, 0 neither. Both 0 moves
/// the whole rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grab {
    x: i8,
    y: i8,
}

const MOVE: Grab = Grab { x: 0, y: 0 };

const HANDLES: [Grab; 8] = [
    Grab { x: -1, y: -1 },
    Grab { x: 0, y: -1 },
    Grab { x: 1, y: -1 },
    Grab { x: -1, y: 0 },
    Grab { x: 1, y: 0 },
    Grab { x: -1, y: 1 },
    Grab { x: 0, y: 1 },
    Grab { x: 1, y: 1 },
];

/// Draws the crop over `video`, the rectangle the upright picture fills on screen.
pub fn show(ui: &mut egui::Ui, video: Rect, editor: &mut Editor) {
    let Some((width, height)) = editor.frame_size() else {
        return;
    };
    if !video.is_positive() {
        return;
    }
    let editing = editor.is_cropping();
    if editor.crop().is_none() && !editing {
        return;
    }
    let crop = pixel_rect(editor.crop().unwrap_or(Crop::full(width, height)));
    let scale = vec2(video.width() / width as f32, video.height() / height as f32);
    let screen = Rect::from_min_max(
        video.min + crop.min.to_vec2() * scale,
        video.min + crop.max.to_vec2() * scale,
    );
    shade_outside(ui.painter(), video, screen, editing);
    if !editing {
        return;
    }
    let mut grabbed = None;
    let body = ui
        .interact(screen, ui.scope_id().with("crop move"), Sense::drag())
        .on_hover_cursor(CursorIcon::Grab);
    grabbed = grabbed.or(drag_of(&body, MOVE));
    for grab in HANDLES {
        let response = handle(ui, screen, grab);
        grabbed = grabbed.or(drag_of(&response, grab));
    }
    let bounds = Rect::from_min_size(egui::Pos2::ZERO, vec2(width as f32, height as f32));
    match grabbed {
        Some(Phase::Start(grab)) => editor.crop_drag = Some(Drag { grab, rect: crop }),
        Some(Phase::Move(delta)) => {
            let ratio = editor.aspect.ratio().map(|ratio| ratio as f32);
            if let Some(drag) = &mut editor.crop_drag {
                drag.rect = reshape(drag.grab, drag.rect, delta / scale, ratio, bounds);
                let crop = pixel_crop(drag.rect);
                editor.set_crop(Some(crop));
            }
        }
        Some(Phase::Stop) => editor.crop_drag = None,
        None => {}
    }
}

enum Phase {
    Start(Grab),
    Move(Vec2),
    Stop,
}

fn drag_of(response: &egui::Response, grab: Grab) -> Option<Phase> {
    if response.drag_started() {
        Some(Phase::Start(grab))
    } else if response.dragged() {
        Some(Phase::Move(response.drag_delta()))
    } else if response.drag_stopped() {
        Some(Phase::Stop)
    } else {
        None
    }
}

fn pixel_rect(crop: Crop) -> Rect {
    Rect::from_min_size(
        pos2(crop.x as f32, crop.y as f32),
        vec2(crop.width as f32, crop.height as f32),
    )
}

/// Each edge on an even pixel, where crops lie, so a dragged side never nudges the others.
fn pixel_crop(rect: Rect) -> Crop {
    let even = |edge: f32| (edge / 2.0).round() as u32 * 2;
    let (x, y) = (even(rect.left()), even(rect.top()));
    Crop {
        x,
        y,
        width: even(rect.right()).saturating_sub(x),
        height: even(rect.bottom()).saturating_sub(y),
    }
}

/// `value` between `low` and `high`, or `low` when a small picture leaves no room between them.
fn within(value: f32, low: f32, high: f32) -> f32 {
    value.min(high).max(low)
}

fn shade_outside(painter: &egui::Painter, video: Rect, crop: Rect, editing: bool) {
    let shade = Color32::from_black_alpha(if editing { 150 } else { 120 });
    for part in [
        Rect::from_min_max(video.min, pos2(video.right(), crop.top())),
        Rect::from_min_max(pos2(video.left(), crop.bottom()), video.max),
        Rect::from_min_max(pos2(video.left(), crop.top()), crop.left_bottom()),
        Rect::from_min_max(crop.right_top(), pos2(video.right(), crop.bottom())),
    ] {
        if part.is_positive() {
            painter.rect_filled(part, 0.0, shade);
        }
    }
    let border = if editing {
        style::TEXT
    } else {
        style::TEXT.gamma_multiply(0.4)
    };
    painter.rect_stroke(
        crop,
        0.0,
        Stroke::new(1.5, border),
        egui::StrokeKind::Middle,
    );
    if editing {
        // Thirds, to help place the subject.
        let faint = Stroke::new(1.0, Color32::from_white_alpha(40));
        for third in [1.0 / 3.0, 2.0 / 3.0] {
            let x = crop.left() + crop.width() * third;
            let y = crop.top() + crop.height() * third;
            painter.line_segment([pos2(x, crop.top()), pos2(x, crop.bottom())], faint);
            painter.line_segment([pos2(crop.left(), y), pos2(crop.right(), y)], faint);
        }
    }
}

fn handle(ui: &mut egui::Ui, crop: Rect, grab: Grab) -> egui::Response {
    let along = |side: i8, from: f32, to: f32| match side {
        -1 => from,
        1 => to,
        _ => (from + to) / 2.0,
    };
    let center = pos2(
        along(grab.x, crop.left(), crop.right()),
        along(grab.y, crop.top(), crop.bottom()),
    );
    let cursor = match (grab.x, grab.y) {
        (0, _) => CursorIcon::ResizeVertical,
        (_, 0) => CursorIcon::ResizeHorizontal,
        (x, y) if x == y => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    };
    let response = ui
        .interact(
            Rect::from_center_size(center, vec2(20.0, 20.0)),
            ui.scope_id().with(("crop handle", grab.x, grab.y)),
            Sense::drag(),
        )
        .on_hover_cursor(cursor);
    let size = if grab.x != 0 && grab.y != 0 {
        vec2(10.0, 10.0)
    } else if grab.x != 0 {
        vec2(5.0, 18.0)
    } else {
        vec2(18.0, 5.0)
    };
    let active = response.hovered() || response.dragged();
    let knob = Rect::from_center_size(center, if active { size + vec2(2.0, 2.0) } else { size });
    let painter = ui.painter();
    painter.rect_filled(knob.expand(1.0), 2.0, Color32::from_black_alpha(160));
    painter.rect_filled(knob, 2.0, style::TEXT);
    response
}

/// The rectangle after dragging `grab` by `delta`, inside `bounds`, at least the smallest
/// crop on each side and, when `ratio` is set, of that shape.
fn reshape(grab: Grab, rect: Rect, delta: Vec2, ratio: Option<f32>, bounds: Rect) -> Rect {
    if grab == MOVE {
        let moved = rect.translate(delta);
        let shift = vec2(
            (bounds.left() - moved.left()).max(0.0) + (bounds.right() - moved.right()).min(0.0),
            (bounds.top() - moved.top()).max(0.0) + (bounds.bottom() - moved.bottom()).min(0.0),
        );
        return moved.translate(shift);
    }
    let least = MIN_CROP_SIDE as f32;
    let mut r = rect;
    match grab.x {
        -1 => r.min.x = within(r.min.x + delta.x, bounds.left(), r.max.x - least),
        1 => r.max.x = bounds.right().min((r.max.x + delta.x).max(r.min.x + least)),
        _ => {}
    }
    match grab.y {
        -1 => r.min.y = within(r.min.y + delta.y, bounds.top(), r.max.y - least),
        1 => {
            r.max.y = bounds
                .bottom()
                .min((r.max.y + delta.y).max(r.min.y + least))
        }
        _ => {}
    }
    match ratio {
        Some(ratio) => held_to(r, grab, ratio, bounds),
        None => r,
    }
}

/// Reshapes a resized rectangle to `ratio`, keeping the sides that weren't grabbed in place
/// (or centered, on an axis not grabbed) and shrinking it to fit `bounds`.
fn held_to(r: Rect, grab: Grab, ratio: f32, bounds: Rect) -> Rect {
    let (mut w, mut h) = if grab.x != 0 {
        (r.width(), r.width() / ratio)
    } else {
        (r.height() * ratio, r.height())
    };
    let room = |side: i8, start: f32, end: f32, low: f32, high: f32| match side {
        -1 => end - low,
        1 => high - start,
        _ => high - low,
    };
    let room_w = room(grab.x, r.min.x, r.max.x, bounds.left(), bounds.right());
    let room_h = room(grab.y, r.min.y, r.max.y, bounds.top(), bounds.bottom());
    let fit = (room_w / w).min(room_h / h).min(1.0);
    w *= fit;
    h *= fit;
    let place = |side: i8, start: f32, end: f32, size: f32, low: f32, high: f32| match side {
        -1 => (end - size, end),
        1 => (start, start + size),
        _ => {
            let from = within((start + end - size) / 2.0, low, high - size);
            (from, from + size)
        }
    };
    let (left, right) = place(grab.x, r.min.x, r.max.x, w, bounds.left(), bounds.right());
    let (top, bottom) = place(grab.y, r.min.y, r.max.y, h, bounds.top(), bounds.bottom());
    Rect::from_min_max(pos2(left, top), pos2(right, bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: Rect = Rect {
        min: pos2(0.0, 0.0),
        max: pos2(1920.0, 1080.0),
    };

    #[test]
    fn a_moved_crop_stops_at_the_edge_of_the_picture() {
        let rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(400.0, 300.0));
        let moved = reshape(MOVE, rect, vec2(-500.0, 2000.0), None, BOUNDS);
        assert_eq!(
            moved,
            Rect::from_min_size(pos2(0.0, 780.0), vec2(400.0, 300.0))
        );
    }

    #[test]
    fn dragging_never_leaves_a_picture_smaller_than_the_smallest_crop() {
        let bounds = Rect::from_min_size(egui::Pos2::ZERO, vec2(40.0, 12.0));
        for grab in HANDLES {
            for ratio in [None, Some(16.0 / 9.0), Some(9.0 / 16.0), Some(1.0)] {
                for delta in [vec2(-50.0, -50.0), vec2(3.3, 1.7), vec2(50.0, 50.0)] {
                    let shaped = reshape(grab, bounds, delta, ratio, bounds);
                    let inside = bounds.expand(0.01).contains_rect(shaped);
                    assert!(inside, "{grab:?} {ratio:?} {delta:?}: {shaped:?}");
                }
            }
        }
    }

    #[test]
    fn a_held_shape_keeps_the_opposite_corner_and_fits_the_picture() {
        let rect = Rect::from_min_size(pos2(1000.0, 500.0), vec2(320.0, 180.0));
        let grab = Grab { x: -1, y: -1 };
        let grown = reshape(grab, rect, vec2(-2000.0, 0.0), Some(16.0 / 9.0), BOUNDS);
        assert_eq!(grown.max, rect.max);
        assert!((grown.width() / grown.height() - 16.0 / 9.0).abs() < 0.01);
        assert!(BOUNDS.contains_rect(grown));
        assert!((grown.top() - 0.0).abs() < 0.01);
    }
}

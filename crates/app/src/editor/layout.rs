//! Where the editor's parts go in the window: a header across the top, the picture with the
//! inspector to its right, and the toolbar and timeline across the bottom.

use eframe::egui::{Rect, pos2, vec2};

pub const HEADER_HEIGHT: f32 = 48.0;
pub const TOOLBAR_HEIGHT: f32 = 52.0;
pub const TIMELINE_HEIGHT: f32 = 104.0;
const BOTTOM_HEIGHT: f32 = TOOLBAR_HEIGHT + TIMELINE_HEIGHT + 14.0;
/// Room around the picture for the crop handles.
const VIDEO_MARGIN: f32 = 16.0;

#[derive(Clone, Copy, Debug)]
pub struct EditorLayout {
    pub header: Rect,
    /// Where the picture is fitted.
    pub video: Rect,
    pub inspector: Rect,
    /// The toolbar and the timeline.
    pub bottom: Rect,
}

pub fn layout(area: Rect) -> EditorLayout {
    let header = Rect::from_min_size(area.min, vec2(area.width(), HEADER_HEIGHT));
    let bottom_top = (area.bottom() - BOTTOM_HEIGHT).max(header.bottom());
    let bottom = Rect::from_min_max(pos2(area.left(), bottom_top), area.max);
    let inspector_width = (area.width() * 0.27)
        .clamp(280.0, 340.0)
        .min(area.width() * 0.5);
    let inspector = Rect::from_min_max(
        pos2(area.right() - inspector_width, header.bottom()),
        pos2(area.right(), bottom.top()),
    );
    let video = Rect::from_min_max(
        pos2(area.left(), header.bottom()),
        pos2(inspector.left(), bottom.top()),
    )
    .shrink(VIDEO_MARGIN);
    EditorLayout {
        header,
        video: if video.is_positive() {
            video
        } else {
            Rect::NOTHING
        },
        inspector,
        bottom,
    }
}

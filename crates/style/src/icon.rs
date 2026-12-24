use egui::{Color32, FontId, Painter, Rect, pos2};

/// Something small to draw on a button, in the color of its text.
#[derive(Clone, Copy)]
pub enum Icon<'a> {
    /// A character of the app's icon font.
    Glyph(&'a str),
    /// For apps without an icon font, and icons that the font doesn't have.
    Drawn(&'a dyn Fn(&Painter, Rect, Color32)),
}

impl<'a> From<&'a str> for Icon<'a> {
    fn from(glyph: &'a str) -> Self {
        Self::Glyph(glyph)
    }
}

impl Icon<'_> {
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        match self {
            Self::Glyph(glyph) => {
                let font = FontId::proportional(rect.height());
                let galley = painter.layout_no_wrap(glyph.into(), font, color);
                // By what is visible, as the height of the line depends on the text font.
                let left = rect.center().x - galley.size().x / 2.0;
                let top = rect.center().y - galley.mesh_bounds.center().y;
                painter.galley(pos2(left, top), galley, color);
            }
            Self::Drawn(draw) => draw(painter, rect, color),
        }
    }
}

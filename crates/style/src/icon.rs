use egui::{Align2, Color32, FontId, Painter, Rect};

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
                painter.text(rect.center(), Align2::CENTER_CENTER, glyph, font, color);
            }
            Self::Drawn(draw) => draw(painter, rect, color),
        }
    }
}

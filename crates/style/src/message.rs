use std::time::{Duration, Instant};

use egui::{Color32, FontId, Rect, Ui, pos2, vec2};

use crate::theme;

const VISIBLE_FOR: Duration = Duration::from_millis(1400);
/// More time to read longer messages.
const PER_CHARACTER: Duration = Duration::from_millis(35);
const LONGEST: Duration = Duration::from_secs(8);
const FADE: Duration = Duration::from_millis(300);
const FRAME: Duration = Duration::from_millis(16);
/// Longer texts are smaller and may take several lines.
const SHORT: usize = 40;

/// Short feedback at the top of the picture that disappears by itself.
#[derive(Debug)]
pub struct Message {
    text: String,
    since: Instant,
}

impl Message {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            since: Instant::now(),
        }
    }

    fn duration(&self) -> Duration {
        let extra = self.text.chars().count().saturating_sub(SHORT / 2) as u32;
        (VISIBLE_FOR + PER_CHARACTER * extra).min(LONGEST)
    }

    pub fn is_over(&self) -> bool {
        self.since.elapsed() >= self.duration() + FADE
    }

    /// Paints it above everything else at the top center of `area`, and asks for the next repaint.
    pub fn show(&self, ui: &Ui, area: Rect) {
        let (age, duration) = (self.since.elapsed(), self.duration());
        if self.is_over() {
            return;
        }
        let fading = age.saturating_sub(duration);
        let opacity = 1.0 - fading.as_secs_f32() / FADE.as_secs_f32();
        // Nothing changes until it starts to fade.
        let next = duration.saturating_sub(age).max(FRAME);
        ui.ctx().request_repaint_after(next);

        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("message"));
        let painter = ui.ctx().layer_painter(layer);
        let is_short = self.text.chars().count() <= SHORT;
        let font = FontId::proportional(if is_short { 18.0 } else { 15.0 });
        let color = theme::TEXT.gamma_multiply(opacity);
        let max_width = (area.width() - 80.0).max(200.0);
        let galley = painter.layout(self.text.clone(), font, color, max_width);
        let corner = pos2(area.center().x - galley.size().x / 2.0, area.top() + 24.0);
        let card = Rect::from_min_size(corner, galley.size()).expand2(vec2(14.0, 8.0));
        let shade = Color32::from_black_alpha((190.0 * opacity) as u8);
        painter.rect_filled(card, 10.0, shade);
        painter.galley(corner, galley, color);
    }
}

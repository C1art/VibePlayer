/// Short on-screen messages like "Volume 60%".
#[derive(Default)]
pub struct Osd(Option<style::Message>);

impl Osd {
    pub fn show(&mut self, text: impl Into<String>) {
        self.0 = Some(style::Message::new(text));
    }

    /// Paints the message at the top center of `area`, below the title.
    pub fn paint(&mut self, ui: &egui::Ui, area: egui::Rect) {
        self.0.take_if(|message| message.is_over());
        if let Some(message) = &self.0 {
            message.show(ui, area.with_min_y(area.top() + 32.0));
        }
    }
}

use egui::{Align2, Context, CornerRadius, ProgressBar, RichText, Vec2};

use crate::{
    Kind,
    buttons::{button, text_link},
    card_frame, theme,
};

/// Offers a new version in the corner without interrupting anything.
#[derive(Clone, Copy, Debug)]
pub struct UpdateCard<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub notes_title: &'a str,
    /// What is new; may be empty.
    pub notes: &'a str,
    pub problem: Option<&'a str>,
    /// The progress from 0 to 1 and its text, while the update is downloaded.
    pub download: Option<(f32, &'a str)>,
    pub update: &'a str,
    pub later: &'a str,
    pub skip: &'a str,
    pub cancel: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateAnswer {
    Update,
    Later,
    /// Never offer this version again.
    Skip,
    CancelDownload,
}

impl UpdateCard<'_> {
    /// `offset` is the distance from the bottom right corner of the window.
    pub fn show(self, context: &Context, offset: Vec2) -> Option<UpdateAnswer> {
        let mut answer = None;
        egui::Area::new(egui::Id::unique("update card"))
            .anchor(Align2::RIGHT_BOTTOM, -offset)
            .order(egui::Order::Foreground)
            .show(context, |ui| {
                card_frame().show(ui, |ui| {
                    ui.set_width(310.0);
                    ui.label(RichText::new(self.title).size(16.0).strong());
                    let subtitle = RichText::new(self.subtitle).small();
                    ui.label(subtitle.color(theme::TEXT_DIM));
                    if !self.notes.is_empty() {
                        egui::CollapsingHeader::new(self.notes_title).show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(140.0)
                                .show(ui, |ui| ui.label(self.notes));
                        });
                    }
                    if let Some((progress, text)) = self.download {
                        ui.add(
                            ProgressBar::new(progress)
                                .desired_height(8.0)
                                .corner_radius(CornerRadius::same(4)),
                        );
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(text).small().color(theme::TEXT_DIM));
                            ui.add_space(8.0);
                            if text_link(ui, self.cancel).clicked() {
                                answer = Some(UpdateAnswer::CancelDownload);
                            }
                        });
                        return;
                    }
                    if let Some(problem) = self.problem {
                        ui.label(RichText::new(problem).color(theme::DANGER));
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (kind, text, meaning) in [
                            (Kind::Primary, self.update, UpdateAnswer::Update),
                            (Kind::Secondary, self.later, UpdateAnswer::Later),
                            (Kind::Ghost, self.skip, UpdateAnswer::Skip),
                        ] {
                            if button(ui, kind, None, text).clicked() {
                                answer = Some(meaning);
                            }
                        }
                    });
                });
            });
        answer
    }
}

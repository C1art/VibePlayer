use egui::{
    Align, Color32, FontId, Label, Layout, Rect, RichText, Role, Sense, TextureId, Ui, UiBuilder,
    Vec2, WidgetInfo, pos2, vec2,
};

use crate::{
    Icon, Kind,
    buttons::{button, finish, icon_button, text_link},
    section_title, theme,
};

const RECENT_WIDTH: f32 = 420.0;
const ROW_HEIGHT: f32 = 58.0;
const PICTURE: Vec2 = vec2(80.0, 45.0);
/// How many recent files fit without scrolling.
const MAX_RECENT: usize = 6;

/// A file on the welcome screen.
#[derive(Clone)]
pub struct Recent<'a> {
    pub name: String,
    pub folder: String,
    /// With its size, to keep the proportions.
    pub picture: Option<(TextureId, Vec2)>,
    /// Shown while there is no picture.
    pub icon: Icon<'a>,
}

/// The texts and pictures of the welcome screen.
pub struct Welcome<'a> {
    /// At least 64 pixels wide and high.
    pub logo: TextureId,
    pub name: &'a str,
    pub hint: &'a str,
    pub open: &'a str,
    pub open_icon: Icon<'a>,
    /// More things to start with: their name and icon.
    pub others: &'a [(&'a str, Icon<'a>)],
    pub shortcuts: &'a str,
    pub settings: &'a str,
    pub settings_icon: Icon<'a>,
    pub error: Option<&'a str>,
    pub recent_title: &'a str,
    pub clear: &'a str,
    pub recent: &'a [Recent<'a>],
}

/// What was clicked on the welcome screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeAnswer {
    Open,
    /// One of the [`Welcome::others`].
    Other(usize),
    OpenRecent(usize),
    ClearRecent,
    Shortcuts,
    Settings,
}

/// The screen without an open file. Fills the rest of `ui`.
pub fn welcome(ui: &mut Ui, content: &Welcome<'_>) -> Option<WelcomeAnswer> {
    let area = ui.available_rect_before_wrap();
    ui.painter().rect_filled(area, 0.0, theme::BACKGROUND);
    let mut answer = None;
    let gear = Rect::from_min_size(area.right_top() + vec2(-52.0, 14.0), Vec2::splat(36.0));
    let mut corner = ui.new_child(UiBuilder::new().max_rect(gear));
    if icon_button(&mut corner, content.settings_icon, 36.0, content.settings).clicked() {
        answer = Some(WelcomeAnswer::Settings);
    }
    let main = Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - 8.0));
    ui.scope_builder(UiBuilder::new().max_rect(main), |ui| {
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    show_start(ui, content, area.height(), &mut answer);
                    if !content.recent.is_empty() {
                        ui.add_space(30.0);
                        show_recent(ui, content, &mut answer);
                    }
                });
            });
    });
    ui.advance_cursor_after_rect(area);
    answer
}

fn show_start(ui: &mut Ui, content: &Welcome<'_>, height: f32, answer: &mut Option<WelcomeAnswer>) {
    let above = if content.recent.is_empty() { 0.3 } else { 0.16 };
    ui.add_space((height * above).max(24.0));
    let (logo, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
    ui.painter()
        .image(content.logo, logo, WHOLE_PICTURE, Color32::WHITE);
    ui.add_space(10.0);
    ui.label(RichText::new(content.name).size(30.0).strong());
    let hint = RichText::new(content.hint).size(15.0);
    ui.label(hint.color(theme::TEXT_DIM));
    ui.add_space(16.0);

    // Rows are not centered by themselves, so the width of the last frame has to do.
    let id = ui.scope_id().with("start buttons");
    let width: f32 = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let row = ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
        let left = ui.cursor().left();
        if button(ui, Kind::Primary, Some(content.open_icon), content.open).clicked() {
            *answer = Some(WelcomeAnswer::Open);
        }
        for (index, (text, icon)) in content.others.iter().enumerate() {
            if button(ui, Kind::Secondary, Some(*icon), text).clicked() {
                *answer = Some(WelcomeAnswer::Other(index));
            }
        }
        if button(ui, Kind::Ghost, None, content.shortcuts).clicked() {
            *answer = Some(WelcomeAnswer::Shortcuts);
        }
        ui.min_rect().right() - left
    });
    if (row.inner - width).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(id, row.inner));
        ui.ctx().request_discard("the buttons have to be centered");
    }
    if let Some(error) = content.error {
        ui.add_space(12.0);
        ui.add(Label::new(RichText::new(error).color(theme::DANGER)).wrap());
    }
}

fn show_recent(ui: &mut Ui, content: &Welcome<'_>, answer: &mut Option<WelcomeAnswer>) {
    let width = RECENT_WIDTH.min(ui.available_width() - 16.0);
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.horizontal(|ui| {
            section_title(ui, content.recent_title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if text_link(ui, content.clear).clicked() {
                    *answer = Some(WelcomeAnswer::ClearRecent);
                }
            });
        });
        for (index, recent) in content.recent.iter().take(MAX_RECENT).enumerate() {
            if show_row(ui, recent) {
                *answer = Some(WelcomeAnswer::OpenRecent(index));
            }
        }
    });
}

fn show_row(ui: &mut Ui, recent: &Recent<'_>) -> bool {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response
        .widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), recent.name.as_str()));
    let is_hovered = response.hovered();
    if is_hovered {
        ui.painter().rect_filled(rect, 8.0, theme::HOVER);
    }
    let corner = rect.left_top() + vec2(6.0, (ROW_HEIGHT - PICTURE.y) / 2.0);
    let frame = Rect::from_min_size(corner, PICTURE);
    ui.painter().rect_filled(frame, 6.0, theme::PANEL_RAISED);
    match recent.picture {
        Some((texture, size)) => {
            let scale = (frame.width() / size.x).min(frame.height() / size.y);
            let place = Rect::from_center_size(frame.center(), size * scale);
            let picture = egui::epaint::RectShape::filled(place, 6.0, Color32::WHITE);
            ui.painter()
                .add(picture.with_texture(texture, WHOLE_PICTURE));
        }
        None => {
            let place = Rect::from_center_size(frame.center(), Vec2::splat(20.0));
            recent.icon.paint(ui.painter(), place, theme::accent_soft());
        }
    }
    let text_width = rect.right() - frame.right() - 20.0;
    let text = |text: &str, size: f32, color, y: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.into(),
            FontId::proportional(size),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_width);
        let galley = ui.painter().layout_job(job);
        let place = pos2(frame.right() + 12.0, y - galley.size().y / 2.0);
        ui.painter().galley(place, galley, color);
    };
    text(&recent.name, 14.5, theme::TEXT, rect.center().y - 9.0);
    text(
        &recent.folder,
        12.0,
        theme::TEXT_DIM,
        rect.center().y + 11.0,
    );
    finish(ui, response, 8.0, is_hovered).clicked()
}

const WHOLE_PICTURE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

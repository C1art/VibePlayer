use egui::{
    Color32, CornerRadius, FontId, Key, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, pos2, vec2,
};

use crate::{ColorTheme, buttons::finish, theme};

/// A switch with its label. The response reports `changed()`.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    toggle_enabled(ui, on, label, true)
}

pub fn toggle_enabled(ui: &mut Ui, on: &mut bool, label: &str, enabled: bool) -> Response {
    const SWITCH: Vec2 = vec2(34.0, 18.0);
    const GAP: f32 = 10.0;
    let enabled = enabled && ui.is_enabled();
    // Long labels go on in the next line instead of out of the window.
    let max_width = if ui.wrap_mode() == egui::TextWrapMode::Extend || !ui.layout().is_vertical() {
        f32::INFINITY
    } else {
        ui.available_width() - SWITCH.x - GAP
    };
    let galley = ui.painter().layout(
        label.into(),
        FontId::proportional(14.0),
        theme::TEXT,
        max_width,
    );
    let size = vec2(SWITCH.x + GAP + galley.size().x, galley.size().y.max(26.0));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(size, sense);
    if enabled && response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, *on, label));
    let alpha = if enabled { 1.0 } else { 0.4 };
    let how_on = ui.ctx().animate_bool(response.id, *on);
    let corner = pos2(rect.left(), rect.center().y - SWITCH.y / 2.0);
    let track = Rect::from_min_size(corner, SWITCH);
    let fill = theme::BORDER.lerp_to_gamma(theme::accent(), how_on);
    let painter = ui.painter();
    painter.rect_filled(track, SWITCH.y / 2.0, fill.gamma_multiply(alpha));
    let knob_x = egui::lerp(track.left() + 9.0..=track.right() - 9.0, how_on);
    // On a light accent, a white knob would vanish into the track.
    let knob = Color32::WHITE.lerp_to_gamma(theme::on_accent(), how_on);
    let knob_place = pos2(knob_x, track.center().y);
    painter.circle_filled(knob_place, 7.0, knob.gamma_multiply(alpha));
    let text_place = pos2(track.right() + GAP, rect.center().y - galley.size().y / 2.0);
    painter.galley_with_override_text_color(text_place, galley, theme::TEXT.gamma_multiply(alpha));
    let is_hovered = enabled && response.hovered();
    finish(ui, response, 8.0, is_hovered)
}

/// A thin slider for a value from 0 to 1. The colored part starts at `origin`, which is 0 for
/// amounts and the neutral place for values that go both ways. The response reports `changed()`.
pub fn slider(ui: &mut Ui, value: &mut f32, origin: f32, width: f32) -> Response {
    const KEY_STEP: f32 = 0.01;
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click_and_drag());
    // The knob stays within the space of the control.
    let track = Rect::from_center_size(rect.center(), vec2(width - 12.0, 4.0));
    let mut target = value.clamp(0.0, 1.0);
    if let Some(pointer) = response.interact_pointer_pos() {
        target = ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0);
    }
    if response.has_focus() {
        let keys = egui::EventFilter {
            horizontal_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, keys));
        let steps = ui.input(|input| {
            input.num_presses(Key::ArrowRight) as f32 - input.num_presses(Key::ArrowLeft) as f32
        });
        target = (target + steps * KEY_STEP).clamp(0.0, 1.0);
    }
    if target != value.clamp(0.0, 1.0) {
        *value = target;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(target), ""));
    let x = |value: f32| egui::lerp(track.x_range(), value);
    let painter = ui.painter();
    painter.rect_filled(track, 2.0, theme::TRACK);
    let used = Rect::from_x_y_ranges(
        x(origin.min(target))..=x(origin.max(target)),
        track.y_range(),
    );
    painter.rect_filled(used, 2.0, theme::accent());
    if origin > 0.0 {
        let mark = [
            pos2(x(origin), track.top() - 3.0),
            pos2(x(origin), track.bottom() + 3.0),
        ];
        painter.line_segment(mark, Stroke::new(1.0, theme::TEXT_DIM));
    }
    let is_used = response.hovered() || response.dragged();
    let radius = if is_used { 6.5 } else { 5.5 };
    painter.circle_filled(pos2(x(target), track.center().y), radius, theme::TEXT);
    finish(ui, response, 6.0, is_used)
}

/// Choices as rounded chips, which go on in the next line when there is no more space. Returns
/// the one that was clicked, unless it is already picked.
pub fn chips(ui: &mut Ui, labels: &[&str], picked: Option<usize>) -> Option<usize> {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
        let mut clicked = None;
        for (index, label) in labels.iter().enumerate() {
            let is_picked = picked == Some(index);
            if chip(ui, label, is_picked).clicked() && !is_picked {
                clicked = Some(index);
            }
        }
        clicked
    })
    .inner
}

/// One choice, filled with the accent color when it is picked.
pub fn chip(ui: &mut Ui, label: &str, is_picked: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(
        label.into(),
        FontId::proportional(13.0),
        Color32::PLACEHOLDER,
    );
    let size = vec2(galley.size().x + 22.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), is_picked, label));
    let is_hovered = response.hovered();
    let border = Stroke::new(1.0, theme::BORDER);
    let (fill, stroke, color) = match (is_picked, is_hovered) {
        (true, _) => (theme::accent(), Stroke::NONE, theme::on_accent()),
        (false, true) => (theme::HOVER, border, theme::TEXT),
        (false, false) => (theme::PANEL_RAISED, border, theme::TEXT),
    };
    let radius = CornerRadius::same(14);
    ui.painter()
        .rect(rect, radius, fill, stroke, StrokeKind::Inside);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    finish(ui, response, 14.0, is_hovered)
}

/// Underlined tabs across the top of a window. Returns the one that was clicked, unless it is
/// already open.
pub fn tabs(ui: &mut Ui, labels: &[&str], open: usize) -> Option<usize> {
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let line = [bar.left_bottom(), bar.right_bottom()];
    ui.painter()
        .line_segment(line, Stroke::new(1.0, theme::BORDER));
    let mut left = bar.left();
    let mut clicked = None;
    for (index, label) in labels.iter().enumerate() {
        let galley = ui.painter().layout_no_wrap(
            (*label).into(),
            FontId::proportional(14.0),
            Color32::PLACEHOLDER,
        );
        let size = vec2(galley.size().x + 24.0, bar.height());
        let rect = Rect::from_min_size(pos2(left, bar.top()), size);
        left = rect.right();
        let id = ui.scope_id().with(("tab", index));
        let response = ui.interact(rect, id, Sense::click());
        let is_open = index == open;
        response.widget_info(|| WidgetInfo::selected(Role::Tab, ui.is_enabled(), is_open, *label));
        let is_hovered = response.hovered();
        let color = if is_open || is_hovered {
            theme::TEXT
        } else {
            theme::TEXT_DIM
        };
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, color);
        if is_open {
            let line = Rect::from_min_max(
                pos2(rect.left() + 8.0, rect.bottom() - 2.5),
                pos2(rect.right() - 8.0, rect.bottom()),
            );
            ui.painter().rect_filled(line, 1.0, theme::accent());
        }
        if finish(ui, response, 6.0, is_hovered).clicked() && !is_open {
            clicked = Some(index);
        }
    }
    clicked
}

/// A dot for every color theme. Returns whether another one was chosen.
pub fn color_swatches(
    ui: &mut Ui,
    chosen: &mut ColorTheme,
    name: impl Fn(ColorTheme) -> &'static str,
) -> bool {
    let before = *chosen;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for theme in ColorTheme::ALL {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
            let is_chosen = *chosen == theme;
            response.widget_info(|| {
                WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), is_chosen, name(theme))
            });
            let painter = ui.painter();
            let is_hovered = response.hovered();
            if is_chosen || is_hovered {
                let ring = if is_chosen {
                    theme::TEXT
                } else {
                    theme::TEXT_DIM
                };
                painter.circle_stroke(rect.center(), 12.0, Stroke::new(2.0, ring));
            }
            painter.circle_filled(rect.center(), 9.0, theme.accent());
            let response = finish(ui, response, 13.0, is_hovered);
            if response.on_hover_text(name(theme)).clicked() {
                *chosen = theme;
            }
        }
    });
    *chosen != before
}

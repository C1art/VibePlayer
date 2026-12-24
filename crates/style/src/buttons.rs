use egui::{
    Color32, CornerRadius, CursorIcon, FontId, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};

use crate::{Icon, theme};

const HEIGHT: f32 = 32.0;
const RADIUS: f32 = 8.0;
const DISABLED: f32 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The one main action of a screen.
    Primary,
    Secondary,
    /// Only text until the pointer is over it.
    Ghost,
}

pub fn button(ui: &mut Ui, kind: Kind, icon: Option<Icon<'_>>, text: &str) -> Response {
    button_enabled(ui, kind, icon, text, true)
}

pub fn button_enabled(
    ui: &mut Ui,
    kind: Kind,
    icon: Option<Icon<'_>>,
    text: &str,
    enabled: bool,
) -> Response {
    let enabled = enabled && ui.is_enabled();
    let galley = ui.painter().layout_no_wrap(
        text.into(),
        FontId::proportional(14.0),
        Color32::PLACEHOLDER,
    );
    let icon_space = if icon.is_some() { 23.0 } else { 0.0 };
    let size = vec2(galley.size().x + icon_space + 28.0, HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, click_if(enabled));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    let is_hovered = enabled && response.hovered();
    let is_pressed = enabled && response.is_pointer_button_down_on();
    let (fill, stroke, color) = match kind {
        Kind::Primary if is_pressed => {
            let fill = theme::accent().gamma_multiply(0.8);
            (fill, Stroke::NONE, theme::on_accent())
        }
        Kind::Primary if is_hovered => (theme::accent_soft(), Stroke::NONE, theme::on_accent()),
        Kind::Primary => (theme::accent(), Stroke::NONE, theme::on_accent()),
        Kind::Secondary => {
            let fill = if is_hovered {
                theme::HOVER
            } else {
                theme::PANEL_RAISED
            };
            (fill, Stroke::new(1.0, theme::BORDER), theme::TEXT)
        }
        Kind::Ghost if is_hovered => (theme::HOVER, Stroke::NONE, theme::TEXT),
        Kind::Ghost => (Color32::TRANSPARENT, Stroke::NONE, theme::TEXT),
    };
    // Disabled parts of the interface are already dimmed as a whole.
    let alpha = if enabled || !ui.is_enabled() {
        1.0
    } else {
        DISABLED
    };
    let color = color.gamma_multiply(alpha);
    let fill = fill.gamma_multiply(alpha);
    let painter = ui.painter();
    painter.rect(rect, RADIUS, fill, stroke, StrokeKind::Inside);
    let mut x = rect.left() + 14.0;
    if let Some(icon) = icon {
        let place = Rect::from_center_size(pos2(x + 8.0, rect.center().y), Vec2::splat(17.0));
        icon.paint(painter, place, color);
        x += icon_space;
    }
    let text_place = pos2(x, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_place, galley, color);
    finish(ui, response, RADIUS, is_hovered)
}

/// A round button without a border.
pub fn icon_button<'a>(
    ui: &mut Ui,
    icon: impl Into<Icon<'a>>,
    size: f32,
    tooltip: &str,
) -> Response {
    icon_button_enabled(ui, icon, size, tooltip, true)
}

pub fn icon_button_enabled<'a>(
    ui: &mut Ui,
    icon: impl Into<Icon<'a>>,
    size: f32,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let enabled = enabled && ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), click_if(enabled));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tooltip));
    let is_hovered = enabled && response.hovered();
    if is_hovered {
        ui.painter()
            .circle_filled(rect.center(), size / 2.0, Color32::from_white_alpha(28));
    }
    let color = match (enabled, is_hovered) {
        (true, true) => theme::TEXT,
        (true, false) => theme::TEXT.gamma_multiply(0.9),
        (false, _) => theme::TEXT.gamma_multiply(DISABLED),
    };
    let place = Rect::from_center_size(rect.center(), Vec2::splat(icon_size(size)));
    icon.into().paint(ui.painter(), place, color);
    finish(ui, response, size / 2.0, is_hovered).on_hover_text(tooltip)
}

/// A square button that stays lit while it is on. The caller changes the state.
pub fn icon_toggle<'a>(
    ui: &mut Ui,
    icon: impl Into<Icon<'a>>,
    size: f32,
    is_on: bool,
    tooltip: &str,
) -> Response {
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, is_on, tooltip));
    let painter = ui.painter();
    let color = if is_on {
        let fill = theme::accent().gamma_multiply(0.25);
        let stroke = Stroke::new(1.0, theme::accent());
        painter.rect(rect, RADIUS, fill, stroke, StrokeKind::Inside);
        theme::accent_soft()
    } else if response.hovered() {
        painter.rect_filled(rect, RADIUS, theme::HOVER);
        theme::TEXT
    } else {
        theme::TEXT.gamma_multiply(0.8)
    };
    let place = Rect::from_center_size(rect.center(), Vec2::splat(icon_size(size)));
    icon.into().paint(painter, place, color);
    let is_hovered = response.hovered();
    finish(ui, response, RADIUS, is_hovered).on_hover_text(tooltip)
}

/// A small rounded button for a value that a click changes, such as a zoom level.
pub fn pill_button(ui: &mut Ui, text: &str, min_width: f32, tooltip: &str) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.into(), FontId::proportional(13.5), theme::TEXT);
    let size = vec2((galley.size().x + 20.0).max(min_width), 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text));
    let is_hovered = response.hovered();
    let fill = Color32::from_white_alpha(if is_hovered { 40 } else { 20 });
    ui.painter().rect_filled(rect, 14.0, fill);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, theme::TEXT);
    finish(ui, response, 14.0, is_hovered).on_hover_text(tooltip)
}

/// Small dim text that brightens under the pointer.
pub fn text_link(ui: &mut Ui, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.into(),
        FontId::proportional(12.0),
        Color32::PLACEHOLDER,
    );
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Link, ui.is_enabled(), text));
    let is_hovered = response.hovered();
    let color = if is_hovered {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    ui.painter().galley(rect.min, galley, color);
    finish(ui, response, 2.0, is_hovered)
}

fn click_if(enabled: bool) -> Sense {
    if enabled {
        Sense::click()
    } else {
        Sense::hover()
    }
}

/// Font icons look right a little larger than half of their button.
fn icon_size(button: f32) -> f32 {
    (button * 0.56).round()
}

/// What all controls have in common: the hand cursor, and a ring while the keyboard is on them.
pub fn finish(ui: &Ui, response: Response, radius: f32, is_hovered: bool) -> Response {
    if is_hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(radius as u8 + 2),
            Stroke::new(1.5, theme::accent_soft()),
            StrokeKind::Middle,
        );
    }
    response
}

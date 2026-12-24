//! The app's own icons on the shared controls of `style`, and the few controls only it needs.

use egui::{Color32, FontId, Rect, Response, RichText, Sense, Stroke, Ui, pos2, vec2};
use style::Kind;

use crate::icons::{self, Icon};

/// Draws one of the app's own icons on a control of the shared style.
macro_rules! icon {
    ($icon:expr) => {
        style::Icon::Drawn(&|painter, rect, color| {
            $crate::icons::paint(painter, rect, $icon, color)
        })
    };
}
pub(crate) use icon;

pub fn button(ui: &mut Ui, kind: Kind, icon: Option<Icon>, text: &str) -> Response {
    button_enabled(ui, kind, icon, text, true)
}

pub fn button_enabled(
    ui: &mut Ui,
    kind: Kind,
    icon: Option<Icon>,
    text: &str,
    enabled: bool,
) -> Response {
    match icon {
        Some(icon) => style::button_enabled(ui, kind, Some(icon!(icon)), text, enabled),
        None => style::button_enabled(ui, kind, None, text, enabled),
    }
}

/// A secondary button that stays lit while `on`, such as preview mode.
pub fn switch_button(ui: &mut Ui, icon: Icon, text: &str, on: bool) -> Response {
    if !on {
        return button(ui, Kind::Secondary, Some(icon), text);
    }
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(14.0),
        Color32::PLACEHOLDER,
    );
    let size = vec2(galley.size().x + 23.0 + 28.0, 32.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    let hovered = response.hovered();
    let fill = style::accent().gamma_multiply(if hovered { 0.35 } else { 0.25 });
    let color = style::accent_soft();
    let painter = ui.painter();
    painter.rect(
        rect,
        8.0,
        fill,
        Stroke::new(1.0, style::accent()),
        egui::StrokeKind::Inside,
    );
    let x = rect.left() + 14.0;
    let place = Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(17.0, 17.0));
    icons::paint(painter, place, icon, color);
    let text_place = pos2(x + 23.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_place, galley, color);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, tooltip: &str) -> Response {
    style::icon_button(ui, icon!(icon), size, tooltip)
}

pub fn icon_toggle(ui: &mut Ui, icon: Icon, on: bool, tooltip: &str) -> Response {
    style::icon_toggle(ui, icon!(icon), 34.0, on, tooltip)
}

/// A pill with a small arrow that opens a menu: attach one with `egui::Popup::menu`.
pub fn menu_pill(ui: &mut Ui, text: &str, tooltip: &str) -> Response {
    // Room on the right for a drawn arrow; the UI font has no arrow glyph.
    let response = style::pill_button(ui, &format!("{text}     "), 0.0, tooltip);
    let tip = response.rect.right_center() + vec2(-12.0, 2.5);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![tip, tip + vec2(-4.0, -5.0), tip + vec2(4.0, -5.0)],
        style::TEXT_DIM,
        Stroke::NONE,
    ));
    response
}

/// A centered slider for a signed value in `-limit..=limit` (e.g. dB), with its label and
/// formatted value. Double-click resets to zero. Returns the new value when it changed.
pub fn balance_slider(
    ui: &mut Ui,
    label: &str,
    value: f32,
    limit: f32,
    format: impl Fn(f32) -> String,
) -> Option<f32> {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).color(style::TEXT_DIM).size(12.5));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format(value)).monospace().size(12.0));
            });
        });
        let width = ui.available_width().min(170.0);
        let mut share = (value / limit + 1.0) / 2.0;
        let response =
            style::slider(ui, &mut share, 0.5, width).on_hover_text("Double-click to reset");
        if response.double_clicked() {
            return Some(0.0);
        }
        response.changed().then_some((share * 2.0 - 1.0) * limit)
    })
    .inner
}

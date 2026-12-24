//! Small pickers for the editor and settings: rows of choice chips, tabs and icon switches.

use eframe::egui::{self, Color32, CornerRadius, FontId, Rect, Response, Sense, Stroke, vec2};

use crate::icons::{self, Icon};

/// Choices as rounded chips that wrap onto more lines when narrow, one of them picked
/// (`None` picks none). Returns the chip clicked, if it isn't the picked one.
pub fn chips(ui: &mut egui::Ui, labels: &[&str], picked: Option<usize>) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (index, label) in labels.iter().enumerate() {
            let selected = picked == Some(index);
            if chip(ui, label, selected).clicked() && !selected {
                clicked = Some(index);
            }
        }
    });
    clicked
}

/// One choice chip, filled with the accent when selected.
pub fn chip(ui: &mut egui::Ui, label: &str, selected: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::proportional(13.0),
        Color32::PLACEHOLDER,
    );
    let size = vec2(galley.size().x + 22.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();
    let (fill, stroke, text) = match (selected, hovered) {
        (true, _) => (style::accent(), Stroke::NONE, style::on_accent()),
        (false, true) => (style::HOVER, Stroke::new(1.0, style::BORDER), style::TEXT),
        (false, false) => (
            style::PANEL_RAISED,
            Stroke::new(1.0, style::BORDER),
            style::TEXT,
        ),
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(14),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, text);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A round icon button that stays lit while `on`. Returns a response that reports
/// `changed()` when clicked.
pub fn icon_toggle(ui: &mut egui::Ui, icon: Icon, on: &mut bool, tooltip: &str) -> Response {
    let size = 34.0;
    let (rect, mut response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let painter = ui.painter();
    let color = if *on {
        painter.rect_filled(rect, 8.0, style::accent().gamma_multiply(0.25));
        painter.rect_stroke(
            rect,
            8.0,
            Stroke::new(1.0, style::accent()),
            egui::StrokeKind::Inside,
        );
        style::accent_soft()
    } else if response.hovered() {
        painter.rect_filled(rect, 8.0, style::HOVER);
        style::TEXT
    } else {
        style::TEXT_DIM
    };
    icons::paint(painter, rect.shrink(size * 0.25), icon, color);
    response.on_hover_text(tooltip)
}

/// Underlined tabs across the top of a window. Returns the tab clicked.
pub fn tabs(ui: &mut egui::Ui, labels: &[&str], picked: usize) -> Option<usize> {
    let mut clicked = None;
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    ui.painter().line_segment(
        [bar.left_bottom(), bar.right_bottom()],
        Stroke::new(1.0, style::BORDER),
    );
    let mut left = bar.left();
    for (index, label) in labels.iter().enumerate() {
        let galley = ui.painter().layout_no_wrap(
            (*label).to_owned(),
            FontId::proportional(14.0),
            Color32::PLACEHOLDER,
        );
        let rect = Rect::from_min_size(
            egui::pos2(left, bar.top()),
            vec2(galley.size().x + 24.0, bar.height()),
        );
        left = rect.right();
        let response = ui
            .interact(rect, ui.scope_id().with(("tab", index)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let selected = index == picked;
        let color = if selected || response.hovered() {
            style::TEXT
        } else {
            style::TEXT_DIM
        };
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, color);
        if selected {
            let line = Rect::from_min_max(
                egui::pos2(rect.left() + 8.0, rect.bottom() - 2.5),
                egui::pos2(rect.right() - 8.0, rect.bottom()),
            );
            ui.painter().rect_filled(line, 1.0, style::accent());
        }
        if response.clicked() && !selected {
            clicked = Some(index);
        }
    }
    clicked
}

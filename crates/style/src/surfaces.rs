use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Mesh, Rect, Response, RichText, Sense,
    Shadow, Shape, Stroke, Ui, pos2, vec2,
};

use crate::{buttons::finish, theme};

/// The frame of everything that floats.
pub fn card_frame() -> Frame {
    Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(18))
        .shadow(Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(140),
        })
}

/// The frame of bars and side panels.
pub fn bar_frame() -> Frame {
    Frame::new()
        .fill(theme::PANEL)
        .inner_margin(Margin::symmetric(12, 0))
}

/// A floating window. Give it `open` to add the close button.
pub fn window(title: &str) -> egui::Window<'_> {
    egui::Window::new(RichText::new(title).size(16.0).strong())
        .frame(card_frame())
        .collapsible(false)
        .resizable(false)
}

pub fn dialog_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(17.0).strong());
}

/// A small dim heading above a group of controls.
pub fn section_title(ui: &mut Ui, text: &str) {
    let text = RichText::new(text.to_uppercase()).size(11.5);
    ui.label(text.color(theme::TEXT_DIM).strong());
}

/// A group of controls that a click on its heading opens and closes. The dot of a marked one shows
/// that something in it is in use, even while it is closed.
pub fn section(
    ui: &mut Ui,
    title: &str,
    starts_open: bool,
    is_marked: bool,
    content: impl FnOnce(&mut Ui),
) {
    let id = ui.scope_id().with(title);
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, starts_open);
    let size = vec2(ui.available_width(), 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        state.toggle(ui);
    }
    let is_hovered = response.hovered();
    let color = if is_hovered {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    };
    let painter = ui.painter();
    let title = painter.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        title.to_uppercase(),
        FontId::proportional(11.5),
        color,
    );
    if is_marked {
        let place = pos2(title.right() + 9.0, rect.center().y);
        painter.circle_filled(place, 3.0, theme::accent());
    }
    caret(
        ui,
        pos2(rect.right() - 9.0, rect.center().y),
        state.openness(ui.ctx()),
        color,
    );
    finish(ui, response, 6.0, is_hovered);
    state.show_body_unindented(ui, |ui| {
        content(ui);
        ui.add_space(6.0);
    });
}

/// Points to the right when closed and down when open.
fn caret(ui: &Ui, center: egui::Pos2, openness: f32, color: Color32) {
    let turn = egui::emath::Rot2::from_angle(openness * std::f32::consts::FRAC_PI_2);
    let points = [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)]
        .map(|corner| center + turn * corner)
        .to_vec();
    ui.painter()
        .add(Shape::line(points, Stroke::new(1.5, color)));
}

/// A short vertical line between groups of buttons in a bar.
pub fn separator(ui: &mut Ui) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 24.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::BORDER);
    ui.add_space(4.0);
}

/// A value to read, such as a time or a size.
pub fn value_chip(ui: &mut Ui, text: &str) -> Response {
    let font = FontId::monospace(13.0);
    let galley = ui.painter().layout_no_wrap(text.into(), font, theme::TEXT);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(16.0, 9.0), Sense::hover());
    ui.painter().rect_filled(rect, 6.0, theme::PANEL_RAISED);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, theme::TEXT);
    response
}

/// A small colored label, such as "Lossless".
pub fn badge(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let font = FontId::proportional(12.0);
    let galley = ui.painter().layout_no_wrap(text.into(), font, color);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(18.0, 6.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), color.gamma_multiply(0.18));
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

/// Keeps controls readable that lie directly on a picture.
pub fn vertical_fade(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

//! The keyboard shortcuts window: grouped rows, each with its keys drawn as keycaps. The
//! split shortcut is changed here by clicking its keys and pressing new ones.

use eframe::egui::{self, Color32, FontId, Key, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use library::KeyBinding;

use crate::{shortcuts, theme, widgets};

/// One key as printed on the keyboard.
#[derive(Clone, Copy)]
enum Cap {
    Text(&'static str),
    Left,
    Right,
    Up,
    Down,
}

use Cap::{Down, Left, Right, Text, Up};

/// Keys pressed together, e.g. Ctrl + O.
type Combo = &'static [Cap];

enum Keys {
    Fixed(Combo),
    /// The user's split shortcut.
    Split,
}

struct Row {
    what: &'static str,
    keys: Keys,
}

const fn row(what: &'static str, keys: Combo) -> Row {
    Row {
        what,
        keys: Keys::Fixed(keys),
    }
}

const SECTIONS: &[(&str, &[Row])] = &[
    (
        "Playback",
        &[
            row("Play or pause", &[Text("Space")]),
            row("Back", &[Left]),
            row("Forward", &[Right]),
            row("Previous frame", &[Text(",")]),
            row("Next frame", &[Text(".")]),
            row("Slower", &[Text("[")]),
            row("Faster", &[Text("]")]),
        ],
    ),
    (
        "Sound and tracks",
        &[
            row("Volume up", &[Up]),
            row("Volume down", &[Down]),
            row("Mute", &[Text("M")]),
            row("Next audio track", &[Text("A")]),
            row("Next subtitle track", &[Text("S")]),
        ],
    ),
    (
        "View",
        &[
            row("Fullscreen", &[Text("F")]),
            row("Leave fullscreen or close a window", &[Text("Esc")]),
            row("File info", &[Text("Tab")]),
            row(
                "Save the frame as a picture",
                &[Text("Ctrl"), Text("Shift"), Text("S")],
            ),
        ],
    ),
    (
        "Editor",
        &[
            row("Open or close the editor", &[Text("E")]),
            row("Set the start at the playhead", &[Text("I")]),
            row("Set the end at the playhead", &[Text("O")]),
            Row {
                what: "Split at the playhead",
                keys: Keys::Split,
            },
            row("Delete or restore the piece at the playhead", &[Text("D")]),
            row(
                "Preview mode: play the edit as it will be saved",
                &[Text("P")],
            ),
            row("Remove the selected split", &[Text("Delete")]),
            row("Undo", &[Text("Ctrl"), Text("Z")]),
            row("Redo", &[Text("Ctrl"), Text("Y")]),
        ],
    ),
    (
        "Files and app",
        &[
            row("Open file", &[Text("Ctrl"), Text("O")]),
            row("Close file", &[Text("Ctrl"), Text("W")]),
            row("Settings", &[Text("Ctrl"), Text(",")]),
            row("Keyboard shortcuts", &[Text("F1")]),
        ],
    ),
];

const WIDTH: f32 = 400.0;
const ROW_HEIGHT: f32 = 34.0;
const CAP_HEIGHT: f32 = 26.0;
/// Room kept on the right for the scroll bar.
const SCROLL_BAR_ROOM: f32 = 16.0;

/// What the split shortcut's row is doing while it waits for new keys.
#[derive(Clone, Copy, PartialEq)]
enum Capture {
    Waiting,
    /// The last keys pressed already belong to another shortcut.
    Taken,
}

fn capture_id() -> egui::Id {
    egui::Id::unique("split shortcut capture")
}

fn capture(ctx: &egui::Context) -> Option<Capture> {
    ctx.data(|data| data.get_temp::<Option<Capture>>(capture_id()).flatten())
}

fn set_capture(ctx: &egui::Context, capture: Option<Capture>) {
    ctx.data_mut(|data| data.insert_temp(capture_id(), capture));
}

/// Whether the window is waiting for new keys, which then aren't shortcuts.
pub fn is_capturing(ctx: &egui::Context) -> bool {
    capture(ctx).is_some()
}

/// Returns whether the split shortcut changed.
pub fn show(ctx: &egui::Context, open: &mut bool, split: &mut KeyBinding) -> bool {
    let mut changed = false;
    let max_height = (ctx.content_rect().height() * 0.75).clamp(200.0, 560.0);
    widgets::window("Keyboard shortcuts")
        .open(open)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            egui::ScrollArea::vertical()
                .max_height(max_height)
                .min_scrolled_height(max_height)
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    for (index, (title, rows)) in SECTIONS.iter().enumerate() {
                        if index > 0 {
                            ui.add_space(12.0);
                        }
                        widgets::section_title(ui, title);
                        ui.add_space(2.0);
                        for row in *rows {
                            match row.keys {
                                Keys::Fixed(keys) => {
                                    shortcut_row(ui, row.what, keys);
                                }
                                Keys::Split => changed |= split_row(ui, row.what, split),
                            }
                        }
                    }
                });
        });
    if !*open {
        set_capture(ctx, None);
    }
    changed
}

/// The split shortcut: click its keys, then press the new ones; Esc keeps the old.
fn split_row(ui: &mut egui::Ui, what: &str, split: &mut KeyBinding) -> bool {
    let ctx = ui.ctx().clone();
    let Some(state) = capture(&ctx) else {
        let response = shortcut_row(ui, what, &caps(split))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Click to change");
        if response.hovered() {
            ui.painter().rect_stroke(
                response.rect.expand2(vec2(4.0, -2.0)),
                6.0,
                Stroke::new(1.0, theme::BORDER),
                StrokeKind::Inside,
            );
        }
        if response.clicked() {
            set_capture(&ctx, Some(Capture::Waiting));
        }
        return false;
    };
    let prompt = match state {
        Capture::Waiting => "Press the new keys",
        Capture::Taken => "Taken, try others",
    };
    let response = shortcut_row(ui, what, &[Text(prompt)]);
    ui.painter().rect_stroke(
        response.rect.expand2(vec2(4.0, -2.0)),
        6.0,
        Stroke::new(1.5, theme::accent()),
        StrokeKind::Inside,
    );
    let pressed = ctx.input_mut(|input| {
        let index = input.events.iter().position(|event| {
            matches!(
                event,
                egui::Event::Key {
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        })?;
        match input.events.remove(index) {
            egui::Event::Key { key, modifiers, .. } => Some((key, modifiers)),
            _ => None,
        }
    });
    match pressed {
        Some((Key::Escape, _)) => set_capture(&ctx, None),
        Some((key, modifiers)) if shortcuts::is_taken(modifiers, key) => {
            set_capture(&ctx, Some(Capture::Taken));
        }
        Some((key, modifiers)) => {
            *split = KeyBinding {
                key: key.name().to_owned(),
                ctrl: modifiers.command,
                shift: modifiers.shift,
                alt: modifiers.alt,
            };
            set_capture(&ctx, None);
            return true;
        }
        None => {}
    }
    false
}

/// The keycaps of a changeable shortcut.
fn caps(binding: &KeyBinding) -> Vec<Cap> {
    let Some((modifiers, key)) = shortcuts::combo(binding) else {
        return vec![Text("None")];
    };
    let mut caps = Vec::new();
    if modifiers.command {
        caps.push(Text("Ctrl"));
    }
    if modifiers.shift {
        caps.push(Text("Shift"));
    }
    if modifiers.alt {
        caps.push(Text("Alt"));
    }
    caps.push(match key {
        Key::ArrowLeft => Left,
        Key::ArrowRight => Right,
        Key::ArrowUp => Up,
        Key::ArrowDown => Down,
        other => Text(other.symbol_or_name()),
    });
    caps
}

fn shortcut_row(ui: &mut egui::Ui, what: &str, keys: &[Cap]) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(WIDTH - SCROLL_BAR_ROOM, ROW_HEIGHT), Sense::click());
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        what,
        FontId::proportional(14.0),
        theme::TEXT,
    );
    // Keys are laid out from the right edge inwards.
    let mut right = rect.right();
    for (index, cap) in keys.iter().rev().enumerate() {
        if index > 0 {
            let plus = pos2(right - 7.0, rect.center().y);
            ui.painter().text(
                plus,
                egui::Align2::CENTER_CENTER,
                "+",
                FontId::proportional(13.0),
                theme::TEXT_DIM,
            );
            right -= 14.0;
        }
        right = keycap(ui, *cap, right, rect.center().y);
    }
    response
}

/// What a keycap shows.
enum Face {
    Label(std::sync::Arc<egui::Galley>),
    Arrow(egui::Vec2),
}

/// Draws a keycap ending at `right`, centered on `center_y`. Returns its left edge.
fn keycap(ui: &egui::Ui, cap: Cap, right: f32, center_y: f32) -> f32 {
    let painter = ui.painter();
    let face = match cap {
        Text(text) => Face::Label(painter.layout_no_wrap(
            text.to_owned(),
            FontId::proportional(13.0),
            Color32::PLACEHOLDER,
        )),
        Left => Face::Arrow(vec2(-1.0, 0.0)),
        Right => Face::Arrow(vec2(1.0, 0.0)),
        Up => Face::Arrow(vec2(0.0, -1.0)),
        Down => Face::Arrow(vec2(0.0, 1.0)),
    };
    let width = match &face {
        Face::Label(galley) => (galley.size().x + 18.0).max(CAP_HEIGHT),
        Face::Arrow(_) => CAP_HEIGHT,
    };
    let rect = Rect::from_min_max(
        pos2(right - width, center_y - CAP_HEIGHT / 2.0),
        pos2(right, center_y + CAP_HEIGHT / 2.0),
    );
    // A slightly deeper edge underneath makes it read as a key.
    painter.rect_filled(rect.translate(vec2(0.0, 2.0)), 6.0, theme::BORDER);
    painter.rect(
        rect,
        6.0,
        theme::PANEL_RAISED,
        Stroke::new(1.0, theme::BORDER),
        StrokeKind::Inside,
    );
    match face {
        Face::Label(galley) => {
            let at = rect.center() - galley.size() / 2.0;
            painter.galley(at, galley, theme::TEXT);
        }
        Face::Arrow(direction) => arrow(painter, rect.center(), direction),
    }
    rect.left()
}

fn arrow(painter: &egui::Painter, center: egui::Pos2, direction: egui::Vec2) {
    let side = vec2(-direction.y, direction.x);
    let reach = 6.0;
    let tip = center + direction * reach;
    let tail = center - direction * reach;
    let stroke = Stroke::new(1.6, theme::TEXT);
    painter.line_segment([tail, tip], stroke);
    let head = 4.0;
    painter.line_segment([tip, tip - direction * head + side * head], stroke);
    painter.line_segment([tip, tip - direction * head - side * head], stroke);
}

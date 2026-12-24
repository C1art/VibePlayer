//! The keyboard shortcuts window: grouped rows, each with its keys drawn as keycaps. The
//! split shortcut is changed here by clicking its keys and pressing new ones.

use eframe::egui::{self, Key, Stroke, StrokeKind, vec2};
use library::KeyBinding;

use crate::shortcuts;

/// Keys as `style::shortcut_row` reads them, e.g. `Ctrl+O`.
type Combo = &'static str;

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
            row("Play or pause", "Space"),
            row("Back", "←"),
            row("Forward", "→"),
            row("Previous frame", ","),
            row("Next frame", "."),
            row("Slower", "["),
            row("Faster", "]"),
        ],
    ),
    (
        "Sound and tracks",
        &[
            row("Volume up", "↑"),
            row("Volume down", "↓"),
            row("Mute", "M"),
            row("Next audio track", "A"),
            row("Next subtitle track", "S"),
        ],
    ),
    (
        "View",
        &[
            row("Fullscreen", "F"),
            row("Leave fullscreen or close a window", "Esc"),
            row("File info", "Tab"),
            row("Save the frame as a picture", "Ctrl+Shift+S"),
        ],
    ),
    (
        "Editor",
        &[
            row("Open or close the editor", "E"),
            row("Set the start at the playhead", "I"),
            row("Set the end at the playhead", "O"),
            Row {
                what: "Split at the playhead",
                keys: Keys::Split,
            },
            row("Delete or restore the piece at the playhead", "D"),
            row("Preview mode: play the edit as it will be saved", "P"),
            row("Remove the selected split", "Delete"),
            row("Undo", "Ctrl+Z"),
            row("Redo", "Ctrl+Y"),
        ],
    ),
    (
        "Files and app",
        &[
            row("Open file", "Ctrl+O"),
            row("Close file", "Ctrl+W"),
            row("Settings", "Ctrl+,"),
            row("Keyboard shortcuts", "F1"),
        ],
    ),
];

const WIDTH: f32 = 400.0;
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
    style::window("Keyboard shortcuts")
        .open(open)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            egui::ScrollArea::vertical()
                .max_height(max_height)
                .min_scrolled_height(max_height)
                .show(ui, |ui| {
                    let room = egui::Margin {
                        right: SCROLL_BAR_ROOM as i8,
                        ..egui::Margin::ZERO
                    };
                    egui::Frame::new().inner_margin(room).show(ui, |ui| {
                        ui.set_width(WIDTH - SCROLL_BAR_ROOM);
                        for (index, (title, rows)) in SECTIONS.iter().enumerate() {
                            if index > 0 {
                                ui.add_space(12.0);
                            }
                            style::section_title(ui, title);
                            ui.add_space(2.0);
                            for row in *rows {
                                match row.keys {
                                    Keys::Fixed(keys) => {
                                        style::shortcut_row(ui, row.what, keys);
                                    }
                                    Keys::Split => changed |= split_row(ui, row.what, split),
                                }
                            }
                        }
                    });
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
        let response = style::shortcut_row(ui, what, &keys(split))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Click to change");
        if response.hovered() {
            ui.painter().rect_stroke(
                response.rect.expand2(vec2(4.0, -2.0)),
                6.0,
                Stroke::new(1.0, style::BORDER),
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
    let response = style::shortcut_row(ui, what, prompt);
    ui.painter().rect_stroke(
        response.rect.expand2(vec2(4.0, -2.0)),
        6.0,
        Stroke::new(1.5, style::accent()),
        StrokeKind::Inside,
    );
    let pressed = ctx.input_mut(|input| {
        let index = input.events.iter().position(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } if !is_modifier(*key)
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

/// Ctrl, Shift and the like arrive as keys of their own, before the key they go with.
fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

/// The keys of a changeable shortcut.
fn keys(binding: &KeyBinding) -> String {
    let Some((modifiers, key)) = shortcuts::combo(binding) else {
        return "None".to_owned();
    };
    let held = [
        (modifiers.command, "Ctrl"),
        (modifiers.shift, "Shift"),
        (modifiers.alt, "Alt"),
    ];
    let mut keys: Vec<&str> = held
        .into_iter()
        .filter_map(|(is_held, name)| is_held.then_some(name))
        .collect();
    keys.push(match key {
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        other => other.symbol_or_name(),
    });
    keys.join("+")
}

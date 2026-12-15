use eframe::egui::{self, Key, Modifiers};
use library::KeyBinding;

use crate::actions::Action;

/// Keyboard shortcuts shared by the player and the editor.
pub fn read(ctx: &egui::Context, seek_step: i64, split: &KeyBinding) -> Vec<Action> {
    if ctx.egui_wants_keyboard_input() || crate::shortcut_help::is_capturing(ctx) {
        return Vec::new();
    }
    let split = combo(split);
    ctx.input_mut(|input| {
        let mut actions = Vec::new();
        if let Some((modifiers, key)) = split
            && input.consume_key(modifiers, key)
        {
            actions.push(Action::SplitHere);
        }
        for (modifiers, key, action) in fixed(seek_step) {
            if input.consume_key(modifiers, key) {
                actions.push(action);
            }
        }
        actions
    })
}

/// The shortcuts that can't be changed.
fn fixed(seek_step: i64) -> [(Modifiers, Key, Action); 30] {
    let none = Modifiers::NONE;
    let ctrl = Modifiers::COMMAND;
    [
        (ctrl, Key::O, Action::ShowOpenDialog),
        (ctrl, Key::W, Action::CloseFile),
        (ctrl, Key::Comma, Action::ToggleSettings),
        // With Shift first: the plain Ctrl+Z would take it too.
        (ctrl | Modifiers::SHIFT, Key::Z, Action::Redo),
        (ctrl, Key::Z, Action::Undo),
        (ctrl, Key::Y, Action::Redo),
        (ctrl | Modifiers::SHIFT, Key::S, Action::Snapshot),
        (
            none,
            Key::ArrowLeft,
            Action::SeekBy {
                seconds: -seek_step,
            },
        ),
        (none, Key::ArrowRight, Action::SeekBy { seconds: seek_step }),
        (none, Key::Space, Action::TogglePlay),
        (none, Key::Comma, Action::StepBack),
        (none, Key::Period, Action::StepForward),
        (none, Key::ArrowUp, Action::VolumeBy(5)),
        (none, Key::ArrowDown, Action::VolumeBy(-5)),
        (none, Key::M, Action::ToggleMute),
        (none, Key::OpenBracket, Action::SpeedDown),
        (none, Key::CloseBracket, Action::SpeedUp),
        (none, Key::F, Action::ToggleFullscreen),
        (none, Key::Escape, Action::ExitFullscreen),
        (none, Key::Tab, Action::ToggleInfo),
        (none, Key::F1, Action::ToggleHelp),
        (none, Key::E, Action::ToggleEditor),
        (none, Key::I, Action::TrimStartHere),
        (none, Key::O, Action::TrimEndHere),
        (none, Key::D, Action::TogglePieceHere),
        (none, Key::P, Action::TogglePreviewMode),
        (none, Key::Delete, Action::RemoveSplit),
        (none, Key::Backspace, Action::RemoveSplit),
        (none, Key::A, Action::CycleAudio),
        (none, Key::S, Action::CycleSubtitles),
    ]
}

/// The keys of a changeable shortcut, if its key has a name egui knows.
pub fn combo(binding: &KeyBinding) -> Option<(Modifiers, Key)> {
    let key = Key::from_name(&binding.key)?;
    let mut modifiers = Modifiers::NONE;
    if binding.ctrl {
        modifiers |= Modifiers::COMMAND;
    }
    if binding.shift {
        modifiers |= Modifiers::SHIFT;
    }
    if binding.alt {
        modifiers |= Modifiers::ALT;
    }
    Some((modifiers, key))
}

/// How a changeable shortcut is written in a tooltip, e.g. `Ctrl+B`.
pub fn label(binding: &KeyBinding) -> String {
    let Some((modifiers, key)) = combo(binding) else {
        return "no key".to_owned();
    };
    let held = [
        (modifiers.command, "Ctrl+"),
        (modifiers.shift, "Shift+"),
        (modifiers.alt, "Alt+"),
    ];
    let mut label: String = held
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| *name)
        .collect();
    label.push_str(key.symbol_or_name());
    label
}

/// Whether `modifiers` and `key` are already a shortcut that can't be changed.
pub fn is_taken(modifiers: Modifiers, key: Key) -> bool {
    fixed(0).iter().any(|(fixed_modifiers, fixed_key, _)| {
        *fixed_key == key
            && fixed_modifiers.command == modifiers.command
            && fixed_modifiers.shift == modifiers.shift
            && fixed_modifiers.alt == modifiers.alt
    })
}

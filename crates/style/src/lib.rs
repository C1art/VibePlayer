//! The look and feel that the Vibe apps share.
//!
//! Knows nothing about any single app: texts, icons and the app's logo are passed in. That way the
//! whole folder can be copied from one app to another.

mod buttons;
mod icon;
mod inputs;
mod keycaps;
mod message;
mod surfaces;
mod text;
mod theme;
mod update_card;
mod welcome;

pub use buttons::{
    Kind, button, button_enabled, icon_button, icon_button_enabled, icon_toggle, pill_button,
    text_link,
};
pub use icon::Icon;
pub use inputs::{chip, chips, color_swatches, slider, tabs, toggle, toggle_enabled};
pub use keycaps::shortcut_row;
pub use message::Message;
pub use surfaces::{
    badge, bar_frame, card_frame, dialog_title, section, section_title, separator, value_chip,
    vertical_fade, window,
};
pub use theme::{
    BACKGROUND, BORDER, ColorTheme, DANGER, FIELD, HOVER, PANEL, PANEL_RAISED, SUCCESS, TEXT,
    TEXT_DIM, TRACK, WARNING, accent, accent_soft, apply, fonts, on_accent,
};
pub use update_card::{UpdateAnswer, UpdateCard};
pub use welcome::{Recent, Welcome, WelcomeAnswer, welcome};

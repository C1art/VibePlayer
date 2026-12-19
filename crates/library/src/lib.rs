//! Settings, recents, resume positions, cut sessions and update preferences, stored in
//! `%APPDATA%\VibePlayer`.

mod error;
mod export_choices;
mod history;
pub mod log;
mod saver;
mod settings;
mod store;

pub use error::LibraryError;
pub use export_choices::{
    AudioFormatChoice, ContainerChoice, ExportChoices, OutputChoice, SizeChoice,
};
pub use history::{CutSession, History, PieceSession, RecentFile, ResumeEntry, TrackSession};
pub use saver::Saver;
pub use settings::{
    ColorTheme, EditorPreferences, KeyBinding, Settings, UpdatePreferences, WindowPlacement,
};
pub use store::{Store, data_dir};

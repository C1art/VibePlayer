use std::path::{Path, PathBuf};

use eframe::egui::{self, TextureHandle};
use library::RecentFile;
use style::{Recent, Welcome, WelcomeAnswer};

use crate::actions::Action;
use crate::icons::{self, Icon};
use crate::theme;
use crate::widgets::icon;

/// The most recent files the screen lists.
const SHOWN: usize = 6;

/// The screen shown with no file open.
pub fn show(
    ui: &mut egui::Ui,
    recents: &[RecentFile],
    poster: &mut dyn FnMut(&Path) -> Option<TextureHandle>,
    error: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let music =
        |painter: &egui::Painter, rect, color| icons::paint(painter, rect, Icon::Music, color);
    let play =
        |painter: &egui::Painter, rect, color| icons::paint(painter, rect, Icon::Play, color);
    let shown = &recents[..recents.len().min(SHOWN)];
    // Kept until the screen is drawn, so the pictures stay loaded.
    let posters: Vec<Option<TextureHandle>> =
        shown.iter().map(|recent| poster(&recent.path)).collect();
    let recent: Vec<Recent> = shown
        .iter()
        .zip(&posters)
        .map(|(recent, still)| Recent {
            name: recent
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| recent.path.display().to_string()),
            folder: recent
                .path
                .parent()
                .map(|folder| folder.display().to_string())
                .unwrap_or_default(),
            picture: still.as_ref().map(|still| (still.id(), still.size_vec2())),
            icon: if is_audio_file(&recent.path) {
                style::Icon::Drawn(&music)
            } else {
                style::Icon::Drawn(&play)
            },
        })
        .collect();
    let answer = style::welcome(
        ui,
        &Welcome {
            logo: theme::icon_texture(ui.ctx()).id(),
            name: "VibePlayer",
            hint: "Drop a video or song here, or open one to start.",
            open: "Open file",
            open_icon: icon!(Icon::Folder),
            others: &[],
            shortcuts: "Shortcuts  F1",
            settings: "Settings (Ctrl + ,)",
            settings_icon: icon!(Icon::Settings),
            error,
            recent_title: "Recent",
            clear: "Clear history",
            recent: &recent,
        },
    );
    actions.extend(answer.and_then(|answer| {
        match answer {
            WelcomeAnswer::Open => Some(Action::ShowOpenDialog),
            WelcomeAnswer::OpenRecent(index) => shown
                .get(index)
                .map(|recent| Action::Open(PathBuf::from(&recent.path))),
            WelcomeAnswer::ClearRecent => Some(Action::ClearRecents),
            WelcomeAnswer::Shortcuts => Some(Action::ToggleHelp),
            WelcomeAnswer::Settings => Some(Action::ToggleSettings),
            WelcomeAnswer::Other(_) => None,
        }
    }));
}

/// Audio files the installer offers VibePlayer for; they get a music note without art.
fn is_audio_file(path: &Path) -> bool {
    const AUDIO: [&str; 8] = ["mp3", "m4a", "aac", "flac", "wav", "ogg", "opus", "wma"];
    path.extension()
        .is_some_and(|extension| AUDIO.iter().any(|a| extension.eq_ignore_ascii_case(a)))
}

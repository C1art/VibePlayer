use std::path::Path;

use eframe::egui::{self, RichText};
use library::{ColorTheme, Settings};

use crate::icons::Icon;
use crate::os::{self, PendingDialog};
use crate::pickers;
use crate::theme;
use crate::updates::Updates;
use crate::widgets::{self, Kind, section_title};

/// Which setting a folder dialog is choosing for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderKind {
    Exports,
    Snapshots,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    General,
    Playback,
    Editor,
}

const TABS: [Tab; 3] = [Tab::General, Tab::Playback, Tab::Editor];

/// The settings window, in tabs. Returns whether a setting changed.
pub fn show(
    ctx: &egui::Context,
    open: &mut bool,
    settings: &mut Settings,
    updates: &mut Updates,
    folder_dialog: &mut Option<(FolderKind, PendingDialog)>,
) -> bool {
    let mut changed = false;
    let tab_id = egui::Id::unique("settings tab");
    let mut tab: Tab = ctx.data(|data| data.get_temp(tab_id)).unwrap_or_default();
    widgets::window("Settings")
        .open(open)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .default_width(400.0)
        .show(ctx, |ui| {
            ui.set_width(400.0);
            let labels = ["General", "Playback", "Editor"];
            let picked = TABS.iter().position(|&t| t == tab).unwrap_or(0);
            if let Some(index) = pickers::tabs(ui, &labels, picked) {
                tab = TABS[index];
            }
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            // The same height for every tab, so the window doesn't jump between them.
            ui.vertical(|ui| {
                ui.set_min_height(250.0);
                changed |= match tab {
                    Tab::General => general(ui, settings, updates),
                    Tab::Playback => playback(ui, settings, folder_dialog),
                    Tab::Editor => editor(ui, settings, folder_dialog),
                };
            });
            ui.add_space(4.0);
            ui.separator();
            about(ui);
        });
    ctx.data_mut(|data| data.insert_temp(tab_id, tab));
    changed
}

fn general(ui: &mut egui::Ui, settings: &mut Settings, updates: &mut Updates) -> bool {
    let mut changed = false;
    section_title(ui, "Color");
    changed |= theme_swatches(ui, &mut settings.theme);
    changed |= widgets::toggle(
        ui,
        &mut settings.resume_playback,
        "Resume files where I left off",
    )
    .changed();
    ui.add_space(6.0);
    section_title(ui, "Updates");
    changed |= widgets::toggle(
        ui,
        &mut settings.updates.check_automatically,
        "Check for updates automatically",
    )
    .changed();
    ui.horizontal(|ui| {
        let check =
            widgets::button_enabled(ui, Kind::Secondary, None, "Check now", !updates.is_busy());
        if check.clicked() {
            updates.check_now();
        }
        if settings.updates.skipped_version.is_some()
            && widgets::button(ui, Kind::Ghost, None, "Stop skipping").clicked()
        {
            settings.updates.skipped_version = None;
            changed = true;
        }
    });
    if let Some(status) = &updates.status {
        ui.add(egui::Label::new(RichText::new(status).color(theme::TEXT_DIM)).wrap());
    }
    changed
}

fn playback(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    folder_dialog: &mut Option<(FolderKind, PendingDialog)>,
) -> bool {
    let mut changed = false;
    section_title(ui, "Video");
    changed |= widgets::toggle(ui, &mut settings.hardware_decoding, "Hardware decoding")
        .on_hover_text(
            "Uses the GPU's video decoder and falls back to software automatically. Applies to \
             the next file.",
        )
        .changed();
    if cfg!(windows) {
        ui.add_enabled_ui(settings.hardware_decoding, |ui| {
            changed |= widgets::toggle(
                ui,
                &mut settings.gpu_frames,
                "Keep decoded video on the GPU",
            )
            .on_hover_text(
                "Shows hardware-decoded frames without copying them through system memory: \
                     less CPU and memory use, most of all at 4K. Applies to the next file.",
            )
            .changed();
        });
        changed |= widgets::toggle(ui, &mut settings.hdr_output, "HDR output")
            .on_hover_text(
                "Shows HDR video with its full brightness instead of toning it down, when \
                 Windows HDR is on as VibePlayer starts. Applies at the next start.",
            )
            .changed();
    }
    ui.add_space(6.0);
    section_title(ui, "Controls");
    ui.horizontal(|ui| {
        ui.label("Skip buttons and arrow keys")
            .on_hover_text("How far the skip buttons and the arrow keys jump");
        let step = settings.seek_step_seconds as f32 / 30.0;
        if let Some(value) = widgets::thin_slider(ui, step, 120.0) {
            let seconds = ((value * 30.0).round() as u32).clamp(1, 30);
            if seconds != settings.seek_step_seconds {
                settings.seek_step_seconds = seconds;
                changed = true;
            }
        }
        widgets::chip(ui, &format!("{}s", settings.seek_step_seconds));
    });
    ui.add_space(6.0);
    section_title(ui, "Snapshots");
    changed |= folder_row(
        ui,
        "Save pictures to",
        &mut settings.snapshot_folder,
        FolderKind::Snapshots,
        folder_dialog,
    );
    changed
}

fn editor(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    folder_dialog: &mut Option<(FolderKind, PendingDialog)>,
) -> bool {
    let mut changed = false;
    let editor = &mut settings.editor;
    section_title(ui, "Cutting");
    changed |= widgets::toggle(ui, &mut editor.snap_to_keyframes, "Snap to keyframes")
        .on_hover_text("The start and splits stick to keyframes, where a cut stays lossless")
        .changed();
    changed |= widgets::toggle(ui, &mut editor.smart_cut, "Frame-accurate cuts (smart cut)")
        .on_hover_text("Re-encodes only the frames up to the next keyframe; the rest is copied")
        .changed();
    ui.horizontal(|ui| {
        ui.label("Split shortcut");
        widgets::chip(ui, &crate::shortcuts::label(&editor.split_key))
            .on_hover_text("Change it in the keyboard shortcuts (F1)");
    });
    ui.add_space(6.0);
    section_title(ui, "Exports");
    ui.horizontal(|ui| {
        ui.label("Re-encoding quality")
            .on_hover_text("For exports that crop, change speed or resize");
        let labels = cut::VideoQuality::ALL.map(cut::VideoQuality::label);
        let picked = cut::VideoQuality::ALL
            .iter()
            .position(|&quality| quality == editor.video_quality);
        if let Some(index) = pickers::chips(ui, &labels, picked) {
            editor.video_quality = cut::VideoQuality::ALL[index];
            changed = true;
        }
    });
    changed |= folder_row(
        ui,
        "Save exports to",
        &mut editor.export_folder,
        FolderKind::Exports,
        folder_dialog,
    );
    changed
}

/// The version, the license and links.
fn about(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("VibePlayer {}", update::current_version()))
                .color(theme::TEXT_DIM),
        );
        ui.label(RichText::new("·").color(theme::TEXT_DIM));
        ui.label(RichText::new("GPL-3.0").color(theme::TEXT_DIM));
        ui.label(RichText::new("·").color(theme::TEXT_DIM));
        ui.hyperlink_to(
            "Releases",
            format!("https://github.com/{}/releases", update::REPOSITORY),
        );
        if let Some(log) = library::log::path() {
            ui.label(RichText::new("·").color(theme::TEXT_DIM));
            if ui
                .link("Log file")
                .on_hover_text("Shows the diagnostic log, for reporting a problem")
                .clicked()
            {
                crate::os::show_in_folder(log);
            }
        }
    });
}

/// A row of color dots, one per theme. Returns whether the choice changed.
fn theme_swatches(ui: &mut egui::Ui, chosen: &mut ColorTheme) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for candidate in ColorTheme::ALL {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
            let painter = ui.painter();
            let selected = *chosen == candidate;
            if selected || response.hovered() {
                let ring = if selected {
                    theme::TEXT
                } else {
                    theme::TEXT_DIM
                };
                painter.circle_stroke(rect.center(), 12.0, egui::Stroke::new(2.0, ring));
            }
            painter.circle_filled(rect.center(), 9.0, theme::swatch(candidate));
            if response.on_hover_text(theme::name(candidate)).clicked() && !selected {
                *chosen = candidate;
                changed = true;
            }
        }
    });
    changed
}

/// A folder setting: the video's own folder, or one the user picked.
fn folder_row(
    ui: &mut egui::Ui,
    label: &str,
    folder: &mut Option<std::path::PathBuf>,
    kind: FolderKind,
    dialog: &mut Option<(FolderKind, PendingDialog)>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        let shown = folder
            .as_deref()
            .map_or_else(|| "The video's folder".to_owned(), short_folder);
        let full = folder.as_deref().map_or_else(
            || "Next to the video".to_owned(),
            |folder| folder.display().to_string(),
        );
        widgets::chip(ui, &shown).on_hover_text(full);
        if folder.is_some()
            && widgets::icon_button(ui, Icon::Close, 26.0, "Use the video's folder again").clicked()
        {
            *folder = None;
            changed = true;
        }
        // Only Windows has a folder picker; elsewhere the folder is set in the settings file.
        if cfg!(windows) {
            let picking = dialog.is_some();
            if widgets::button_enabled(ui, Kind::Ghost, None, "Choose…", !picking).clicked() {
                *dialog = os::folder_dialog(folder.as_deref()).map(|pending| (kind, pending));
            }
        }
    });
    changed
}

/// The last two folders of a path, e.g. `…\Videos\Clips`, to keep the row short.
fn short_folder(folder: &Path) -> String {
    let parts: Vec<String> = folder
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .filter(|part| !part.is_empty() && part != "/" && part != "\\")
        .collect();
    let separator = std::path::MAIN_SEPARATOR;
    match parts.len() {
        0 => folder.display().to_string(),
        1 | 2 => folder.display().to_string(),
        n => format!("…{separator}{}{separator}{}", parts[n - 2], parts[n - 1]),
    }
}

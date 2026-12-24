use std::time::Instant;

use eframe::egui;
use library::{Settings, log};
use style::UpdateAnswer;
use update::{Download, Release, UpdateCheck, UpdateError};

use crate::app::unix_now;

/// The update flow: background check, the "Update / Ask later / Skip" prompt, the download,
/// and launching the installer.
#[derive(Default)]
pub struct Updates {
    check: Option<(UpdateCheck, bool)>,
    /// When the last automatic check started, for the daily re-check while running.
    last_automatic: Option<Instant>,
    offer: Option<Release>,
    download: Option<Download>,
    /// A downloaded installer waiting for an export to finish, since installing closes the app.
    installer: Option<std::path::PathBuf>,
    /// Feedback for checks the user started from Settings.
    pub status: Option<String>,
}

pub enum UpdateOutcome {
    None,
    SettingsChanged,
    /// The installer is running; the app should close so it can replace files.
    InstallerLaunched,
}

impl Updates {
    /// Checks in the background at launch, so a new release is offered right away.
    pub fn start_automatic(&mut self, settings: &Settings) {
        if settings.updates.check_automatically && self.check.is_none() {
            self.last_automatic = Some(Instant::now());
            self.check = Some((UpdateCheck::start(), false));
        }
    }

    /// Checks again once a day for people who leave the player open, and as soon as automatic
    /// checks are turned on if they were off at launch.
    pub fn tick(&mut self, settings: &Settings) {
        let due = self
            .last_automatic
            .is_none_or(|last| last.elapsed() >= update::RECHECK_INTERVAL);
        if due && self.offer.is_none() && self.download.is_none() {
            self.start_automatic(settings);
        }
    }

    pub fn check_now(&mut self) {
        if self.check.is_none() {
            self.status = Some("Checking…".into());
            self.check = Some((UpdateCheck::start(), true));
        }
    }

    /// How far the installer download has come, while one runs.
    pub fn download_progress(&self) -> Option<f32> {
        self.download.as_ref().map(fraction_of)
    }

    pub fn is_busy(&self) -> bool {
        self.check.is_some() || self.download.is_some()
    }

    /// `exporting` holds back the installer, which closes the app, until the export is done.
    pub fn poll(&mut self, settings: &mut Settings, exporting: bool) -> UpdateOutcome {
        let mut outcome = UpdateOutcome::None;
        if let Some((check, manual)) = &self.check
            && let Some(result) = check.poll()
        {
            let manual = *manual;
            self.check = None;
            self.status = None;
            match result {
                Ok(release) => {
                    log::info(format!(
                        "update check: latest release is {}",
                        release.version
                    ));
                    settings.updates.last_check = Some(unix_now());
                    outcome = UpdateOutcome::SettingsChanged;
                    let skipped = if manual {
                        None
                    } else {
                        settings.updates.skipped_version.as_deref()
                    };
                    if update::should_offer(&update::current_version(), &release.version, skipped) {
                        self.offer = Some(release);
                    } else if manual {
                        self.status = Some("You're on the latest version.".into());
                    }
                }
                Err(error) => {
                    log::warn(format!("update check failed: {error}"));
                    if manual {
                        self.status = Some(describe(&error));
                    }
                }
            }
        }
        if let Some(download) = &mut self.download
            && let Some(result) = download.poll()
        {
            self.download = None;
            match result {
                Ok(installer) => self.installer = Some(installer),
                Err(error) => {
                    log::error(format!("update failed: {error}"));
                    self.status = Some(describe(&error));
                }
            }
        }
        if exporting {
            if self.installer.is_some() {
                self.status = Some("The update installs when the export finishes.".into());
            }
            return outcome;
        }
        if let Some(installer) = self.installer.take() {
            match launch_installer(installer) {
                Ok(()) => {
                    log::info("update downloaded; starting the installer");
                    return UpdateOutcome::InstallerLaunched;
                }
                Err(error) => {
                    log::error(format!("update failed: {error}"));
                    self.status = Some(describe(&error));
                }
            }
        }
        outcome
    }

    /// The prompt card, while there's an update to offer. Returns true if settings changed.
    pub fn show(&mut self, ctx: &egui::Context, settings: &mut Settings) -> bool {
        let Some(release) = self.offer.clone() else {
            return false;
        };
        let title = format!("VibePlayer {} is available", release.version);
        let subtitle = format!("You have {}.", update::current_version());
        let progress = self.download.as_ref().map(|download| {
            ctx.request_repaint();
            (fraction_of(download), amount_of(download))
        });
        let answer = style::UpdateCard {
            title: &title,
            subtitle: &subtitle,
            notes_title: "What's new",
            notes: release.notes.trim(),
            problem: self.status.as_deref(),
            download: progress
                .as_ref()
                .map(|(fraction, amount)| (*fraction, amount.as_str())),
            update: "Update",
            later: "Ask later",
            skip: "Skip this version",
            cancel: "Cancel",
        }
        .show(ctx, egui::vec2(20.0, 124.0));
        match answer {
            Some(UpdateAnswer::Update) => match release.installer {
                Some(asset) if cfg!(windows) => {
                    self.status = None;
                    self.download = Some(Download::start(asset));
                }
                _ => ctx.open_url(egui::OpenUrl::new_tab(&release.page)),
            },
            Some(UpdateAnswer::Later) => self.offer = None,
            Some(UpdateAnswer::Skip) => {
                settings.updates.skipped_version = Some(release.version.to_string());
                self.offer = None;
                return true;
            }
            Some(UpdateAnswer::CancelDownload) => {
                if let Some(download) = &self.download {
                    download.cancel();
                }
            }
            None => {}
        }
        false
    }
}

fn fraction_of(download: &Download) -> f32 {
    let (received, total) = download.progress();
    total.map_or(0.0, |total| received as f32 / total.max(1) as f32)
}

/// How much has arrived, such as "3.1 of 60.0 MB".
fn amount_of(download: &Download) -> String {
    let megabytes = |bytes: u64| bytes as f64 / 1_000_000.0;
    match download.progress() {
        (received, Some(total)) => {
            format!("{:.1} of {:.1} MB", megabytes(received), megabytes(total))
        }
        (received, None) => format!("{:.1} MB", megabytes(received)),
    }
}

fn describe(error: &UpdateError) -> String {
    match error {
        UpdateError::Network(message) if message.contains("404") => {
            "No releases have been published yet.".into()
        }
        other => format!("Update failed: {other}"),
    }
}

/// Starts the installer quietly; it closes and restarts VibePlayer itself.
fn launch_installer(path: std::path::PathBuf) -> Result<(), UpdateError> {
    std::process::Command::new(path)
        .args([
            "/SILENT",
            "/SP-",
            "/NOCANCEL",
            "/CLOSEAPPLICATIONS",
            "/RESTARTAPPLICATIONS",
        ])
        .spawn()
        .map(drop)
        .map_err(UpdateError::Io)
}

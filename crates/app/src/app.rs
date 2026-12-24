use std::path::PathBuf;

use crossbeam::channel::Receiver;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CursorIcon};
use library::{History, Saver, Settings, Store, log};
use media::{HardwareDecoding, Speed, VideoOptions};
use playback::{LoadState, PlayerOptions};

use crate::actions::Action;
use crate::editor::Editor;
use crate::os::{MediaControls, PendingDialog, StayAwake, Taskbar};
use crate::osd::Osd;
use crate::session::Session;
use crate::subtitles::SubtitleOverlay;
use crate::window_state::WindowTracker;
use crate::{diagnostics, shortcut_help, shortcuts, theme, video_view, welcome};

/// Controls hide after the pointer rests this long during playback.
const CONTROLS_IDLE: Duration = Duration::from_millis(2200);

pub struct VibePlayerApp {
    pub(crate) saver: Option<Saver>,
    window: WindowTracker,
    native_window: Option<crate::os::NativeWindow>,
    pub(crate) settings: Settings,
    pub(crate) history: History,
    pub(crate) recent_posters: crate::recent_posters::RecentPosters,
    pub(crate) session: Option<Session>,
    pub(crate) error: Option<String>,
    pub(crate) osd: Osd,
    pub(crate) info_open: bool,
    pub(crate) help_open: bool,
    pub(crate) settings_open: bool,
    pub(crate) updates: crate::updates::Updates,
    pub(crate) high_bit_depth: Option<bool>,
    pub(crate) render_state: Option<eframe::egui_wgpu::RenderState>,
    pub(crate) last_activity: Instant,
    pub(crate) last_scrub: Option<Instant>,
    pub(crate) pending_scrub: Option<Action>,
    /// Playback was paused for a playhead drag and resumes when it is let go.
    pub(crate) resume_after_scrub: bool,
    pub(crate) scroll_accumulator: f32,
    pub(crate) subtitles: SubtitleOverlay,
    pub(crate) open_dialog: Option<PendingDialog>,
    /// Choosing the folder exports or snapshots go to, from the settings.
    pub(crate) folder_dialog: Option<(crate::settings_window::FolderKind, PendingDialog)>,
    pub(crate) snapshots: crate::snapshot::Snapshots,
    /// The turn the renderer was last given for the editor's preview.
    pub(crate) applied_turn: media::Rotation,
    pub(crate) media_controls: MediaControls,
    pub(crate) taskbar: Taskbar,
    pub(crate) awake: StayAwake,
    /// How decoded pictures can stay on the renderer's GPU, where supported.
    gpu_sharing: Option<media::GpuSharing>,
    pub(crate) fullscreen: bool,
    pub(crate) editor: Option<Editor>,
    /// Files sent by later launches of the app.
    pub(crate) instance_requests: Option<Receiver<PathBuf>>,
}

impl VibePlayerApp {
    pub fn new(
        creation: &eframe::CreationContext<'_>,
        store: Option<Store>,
        settings: Settings,
        initial_file: Option<PathBuf>,
        instance_requests: Option<Receiver<PathBuf>>,
    ) -> VibePlayerApp {
        // Segoe UI on Windows, read from disk; about 0.3 ms.
        creation.egui_ctx.set_fonts(style::fonts());
        theme::apply(&creation.egui_ctx, settings.theme);
        let native_window = crate::os::NativeWindow::of(creation);
        crate::window_state::place(native_window, settings.window, &creation.egui_ctx);
        let window = WindowTracker::new(native_window, settings.window);
        if let Some(native_window) = native_window {
            // The taskbar shows the window's large icon, which only the exe's resources give.
            crate::os::show_app_icon(native_window, settings.theme);
        }
        let history = store.as_ref().map(Store::load_history).unwrap_or_default();
        let high_bit_depth = creation.wgpu_render_state.as_ref().map(video_view::install);
        diagnostics::log_startup(creation, high_bit_depth);
        let mut app = VibePlayerApp {
            saver: store.map(Saver::spawn),
            settings,
            window,
            native_window,
            history,
            recent_posters: Default::default(),
            session: None,
            error: None,
            osd: Osd::default(),
            info_open: false,
            help_open: false,
            settings_open: false,
            updates: crate::updates::Updates::default(),
            high_bit_depth,
            render_state: creation.wgpu_render_state.clone(),
            last_activity: Instant::now(),
            last_scrub: None,
            pending_scrub: None,
            resume_after_scrub: false,
            scroll_accumulator: 0.0,
            subtitles: SubtitleOverlay::default(),
            open_dialog: None,
            folder_dialog: None,
            snapshots: Default::default(),
            applied_turn: media::Rotation::None,
            media_controls: MediaControls::new(creation),
            taskbar: Taskbar::new(&creation.egui_ctx),
            gpu_sharing: creation
                .wgpu_render_state
                .as_ref()
                .and_then(|state| render::gpu_sharing(&state.device)),
            awake: StayAwake::No,
            fullscreen: false,
            editor: None,
            instance_requests,
        };
        app.updates.start_automatic(&app.settings);
        if let Some(path) = initial_file {
            app.open(path, Instant::now());
        }
        app
    }

    pub(crate) fn player_options(&self, path: &std::path::Path) -> PlayerOptions {
        let hardware = if self.settings.hardware_decoding {
            HardwareDecoding::Auto
        } else {
            HardwareDecoding::Off
        };
        let start_at = self
            .settings
            .resume_playback
            .then(|| self.history.resume_position(path))
            .flatten();
        PlayerOptions {
            video: VideoOptions {
                hardware,
                high_bit_depth: self.high_bit_depth.unwrap_or(false),
                deinterlace: true,
                gpu: self.gpu_sharing.filter(|_| self.settings.gpu_frames),
            },
            volume: audio::Volume::from_percent(i32::from(self.settings.volume)),
            muted: self.settings.muted,
            speed: Speed::NORMAL,
            start_at,
            autoplay: true,
        }
    }

    pub(crate) fn open(&mut self, path: PathBuf, now: Instant) {
        self.close_file();
        let options = self.player_options(&path);
        if let Some(start) = options.start_at {
            let resumed =
                cut::ClockTime::new(start, cut::Timebase::MICROS, cut::ClockPrecision::Seconds);
            self.osd.show(format!("Resuming at {resumed}"));
        }
        self.error = None;
        self.session = Some(Session::open(path, options, now));
    }

    /// Closes the current file, remembering where it stopped.
    pub(crate) fn close_file(&mut self) {
        self.close_editor();
        self.resume_after_scrub = false;
        // The last picture may hold GPU textures shared with the decoder; let them go now.
        if let Some(render_state) = &self.render_state {
            video_view::clear(render_state);
        }
        if let Some(session) = self.session.take() {
            let player = &session.player;
            if let LoadState::Ready(_) = player.state() {
                let position = if player.has_ended() {
                    player.duration().unwrap_or(player.position())
                } else {
                    player.position()
                };
                self.history.record_position(
                    player.path(),
                    position,
                    player.duration(),
                    unix_now(),
                );
                self.save_history();
            }
        }
        self.subtitles = SubtitleOverlay::default();
        self.info_open = false;
    }

    pub(crate) fn save_history(&self) {
        if let Some(saver) = &self.saver {
            saver.save_history(&self.history);
        }
    }

    /// Recolors the interface and the app icon: the window's, and on Windows the icon the
    /// shell shows for shortcuts and VibePlayer's videos.
    fn apply_theme(&self, ctx: &egui::Context) {
        let theme = self.settings.theme;
        theme::apply(ctx, theme);
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(theme::icon(theme))));
        if let Some(window) = self.native_window {
            crate::os::show_app_icon(window, theme);
        }
    }

    pub(crate) fn save_settings(&self) {
        if let Some(saver) = &self.saver {
            saver.save_settings(&self.settings);
        }
    }

    pub(crate) fn controls_visible(&self, ctx: &egui::Context, over_controls: bool) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let idle = self.last_activity.elapsed() > CONTROLS_IDLE;
        let menus_open = egui::Popup::is_any_open(ctx);
        !session.player.is_playing() || !idle || over_controls || menus_open
    }
}

impl eframe::App for VibePlayerApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        if self.high_bit_depth.is_none() {
            self.high_bit_depth = frame.wgpu_render_state().map(video_view::install);
        }
        let mut actions = self.media_controls.poll();
        actions.extend(self.taskbar.poll());
        let input_activity = ctx.input(|input| {
            input.pointer.delta() != egui::Vec2::ZERO
                || input.pointer.any_down()
                || !input.events.is_empty()
        });
        if input_activity {
            self.last_activity = now;
        }
        if let Some(path) = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .find(|path| !path.as_os_str().is_empty())
        }) {
            actions.push(Action::Open(path));
        }
        if let Some(requests) = &self.instance_requests {
            for path in requests.try_iter() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                if !path.as_os_str().is_empty() {
                    actions.push(Action::Open(path));
                }
            }
        }
        self.poll_dialogs(&ctx, &mut actions);
        self.poll_snapshot();
        if self.snapshots.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        self.follow_editor_turn();
        self.fullscreen = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
        self.window.observe(&ctx);
        actions.extend(shortcuts::read(
            &ctx,
            i64::from(self.settings.seek_step_seconds),
            &self.settings.editor.split_key,
        ));
        self.poll_session(&ctx, frame, now);
        self.follow_preview();
        if let Some(editor) = &mut self.editor {
            if let Some(session) = &mut self.session {
                editor.follow_player(&mut session.player);
            }
            if editor.poll() {
                ctx.request_repaint();
            }
        }

        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, Color32::BLACK);
        let over_controls = match &mut self.session {
            None => {
                self.recent_posters.poll(&ctx);
                let history = &self.history;
                let posters = &mut self.recent_posters;
                let mut poster =
                    |path: &std::path::Path| posters.get(path, history.resume_position(path));
                welcome::show(
                    ui,
                    &history.recents,
                    &mut poster,
                    self.error.as_deref(),
                    &mut actions,
                );
                false
            }
            Some(_) => self.show_player(ui, area, &mut actions),
        };
        if self.help_open
            && shortcut_help::show(
                &ctx,
                &mut self.help_open,
                &mut self.settings.editor.split_key,
            )
        {
            self.save_settings();
            if let Some(editor) = &mut self.editor {
                editor.load_preferences(&self.settings.editor);
            }
        }
        let mut settings_changed = false;
        if self.settings_open {
            let theme = self.settings.theme;
            let outcome = crate::settings_window::show(
                &ctx,
                &mut self.settings_open,
                &mut self.settings,
                &mut self.updates,
                &mut self.folder_dialog,
                self.history.cut_sessions.len(),
            );
            settings_changed |= outcome.settings_changed;
            if outcome.clear_saved_edits {
                self.history.forget_cut_sessions();
                self.save_history();
                self.osd.show("Saved edits cleared");
            }
            if self.settings.theme != theme {
                self.apply_theme(&ctx);
            }
        }
        self.updates.tick(&self.settings);
        let exporting = self.editor.as_ref().is_some_and(Editor::is_exporting);
        match self.updates.poll(&mut self.settings, exporting) {
            crate::updates::UpdateOutcome::SettingsChanged => settings_changed = true,
            crate::updates::UpdateOutcome::InstallerLaunched => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            crate::updates::UpdateOutcome::None => {}
        }
        settings_changed |= self.updates.show(&ctx, &mut self.settings);
        if settings_changed {
            if let Some(editor) = &mut self.editor {
                editor.load_preferences(&self.settings.editor);
            }
            self.save_settings();
        }
        if self.updates.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(200));
        } else {
            // Wakes an idle window now and then so the daily re-check can run.
            ctx.request_repaint_after(Duration::from_secs(3600));
        }
        self.osd.paint(ui, area);
        let hide_cursor = self.session.is_some()
            && self.editor.is_none()
            && !self.help_open
            && !self.settings_open
            && !self.controls_visible(&ctx, over_controls);
        if hide_cursor {
            ctx.set_cursor_icon(CursorIcon::None);
        }
        self.hold_playback_while_scrubbing(&actions);
        self.handle_scrub_throttle(&ctx, &mut actions, now);
        for action in actions {
            self.apply(&ctx, action, now);
        }
        self.resume_after_scrubbing(&ctx, now);
        self.update_media_controls();
        if self.session.as_ref().is_some_and(|s| s.player.is_playing()) {
            ctx.request_repaint_after(CONTROLS_IDLE);
        }
    }

    fn on_exit(&mut self) {
        // Dropping the editor cancels a running export and removes its temp file.
        self.close_file();
        self.settings.window = self.window.placement();
        if let Some(saver) = &self.saver {
            saver.save_settings(&self.settings);
            saver.save_history(&self.history);
            saver.flush();
        }
        log::info("closed");
        log::flush(Duration::from_secs(1));
    }
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

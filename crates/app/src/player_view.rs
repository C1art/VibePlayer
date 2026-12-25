//! The open file on screen: the picture or cover art, subtitles and the controls over it.

use std::rc::Rc;

use cut::Ticks;
use eframe::egui::{self, Color32, Rect, Sense};

use crate::actions::Action;
use crate::app::VibePlayerApp;
use crate::controls::{self, ControlsState};
use crate::editor;
use crate::info_panel::{self, PlaybackStats};
use crate::video_view;

impl VibePlayerApp {
    /// Draws the video, subtitles and controls. Returns whether the pointer is over controls.
    pub(crate) fn show_player(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        actions: &mut Vec<Action>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let pointer_near_controls = ctx.pointer_hover_pos().is_some_and(|p| {
            p.y > area.bottom() - controls::HEIGHT || p.y < area.top() + controls::TOP_HEIGHT
        });
        let visible = self.controls_visible(&ctx, pointer_near_controls);
        let Some(session) = &mut self.session else {
            return false;
        };
        // Only the picture takes clicks: blank parts of the panels below must not toggle play.
        let editor_layout = self.editor.as_ref().map(|_| editor::layout(area));
        let clickable = match editor_layout {
            Some(layout) => layout.video,
            None => {
                let panel_height = if visible { controls::HEIGHT } else { 0.0 };
                Rect::from_min_max(
                    area.min,
                    egui::pos2(area.right(), (area.bottom() - panel_height).max(area.top())),
                )
            }
        };
        let response = ui.interact(clickable, egui::Id::unique("video area"), Sense::click());
        if response.double_clicked() {
            actions.push(Action::ToggleFullscreen);
        } else if response.clicked() {
            actions.push(Action::TogglePlay);
        }
        if response.hovered() {
            self.scroll_accumulator += wheel_notches(&ctx);
            while self.scroll_accumulator.abs() >= 1.0 {
                let step = self.scroll_accumulator.signum();
                actions.push(Action::VolumeBy(5 * step as i32));
                self.scroll_accumulator -= step;
            }
        }
        let Some(opened) = session.player.opened().cloned() else {
            paint_loading(ui, area, &session.file_name());
            return false;
        };
        let full_area = area;
        let area = editor_layout.map_or(area, |layout| layout.video);
        // The editor's turn shows in the preview before it is exported.
        let sideways = self.applied_turn.is_sideways();
        let video_rect = session.player.current_frame().map(|frame| {
            let aspect = frame.display_aspect();
            video_view::fit(area, if sideways { 1.0 / aspect } else { aspect })
        });
        if let Some(rect) = video_rect {
            video_view::paint(ui, rect);
            if let Some(editor) = &mut self.editor {
                editor::show_crop(ui, rect, editor);
            }
        } else if opened.video.is_none() {
            paint_audio_only(ui, area, &opened.info, session.cover());
        }
        let subtitle = session.player.active_subtitle().cloned();
        let inset = if visible {
            controls::HEIGHT + 8.0
        } else {
            24.0
        };
        self.subtitles
            .paint(ui, video_rect.unwrap_or(area), inset, subtitle.as_ref());
        let duration = session.player.duration().unwrap_or(Ticks::ZERO);
        let mut over = false;
        if let Some(editor) = &mut self.editor {
            let editor_actions = editor::show_panel(
                ui,
                full_area,
                editor,
                session.player.position(),
                session.player.is_playing(),
            );
            actions.extend(editor_actions.into_iter().map(Action::Editor));
            over = true;
        } else if visible {
            let state = ControlsState {
                playing: session.player.is_playing(),
                ended: session.player.has_ended(),
                position: session.player.position(),
                duration,
                volume: session.player.volume(),
                muted: session.player.is_muted(),
                speed: session.player.speed(),
                fullscreen: self.fullscreen,
                seek_step_seconds: self.settings.seek_step_seconds,
                info: &opened.info,
                audio: opened.audio,
                subtitle_stream: opened.subtitle,
                highlight: None,
                chapters: Rc::clone(&session.chapters),
            };
            let mut preview = |at: Ticks| session.thumbnail(&ctx, at);
            over = controls::show(ui, area, &state, &mut preview, actions);
            paint_title(ui, area, &opened.info.file_name());
            over |= controls::top_bar(ui, area, actions);
        }
        if self.info_open {
            let stats = PlaybackStats {
                hardware_decoding: session.player.hardware_decoding(),
                dropped_frames: session.player.dropped_frames(),
                audio_error: session.player.audio_error().map(ToString::to_string),
            };
            info_panel::show(&ctx, &mut self.info_open, &opened.info, &stats);
        }
        over
    }
}

fn paint_loading(ui: &egui::Ui, area: Rect, name: &str) {
    ui.painter().text(
        area.center(),
        egui::Align2::CENTER_CENTER,
        format!("Opening {name}…"),
        egui::FontId::proportional(16.0),
        style::TEXT_DIM,
    );
}

/// An audio file: its cover art (or a music note) with the title and artist from its tags.
fn paint_audio_only(
    ui: &egui::Ui,
    area: Rect,
    info: &media::MediaInfo,
    cover: Option<&egui::TextureHandle>,
) {
    let tag = |key: &str| {
        info.metadata
            .iter()
            .find(|(name, value)| name.eq_ignore_ascii_case(key) && !value.trim().is_empty())
            .map(|(_, value)| value.trim().to_owned())
    };
    let title = tag("title").unwrap_or_else(|| info.file_name());
    let byline = [tag("artist"), tag("album")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("  ·  ");
    // Leaves room for the title and controls: the art sits a little above the middle.
    let side = (area.height() * 0.45)
        .min(area.width() * 0.6)
        .clamp(64.0, 360.0);
    let art = Rect::from_center_size(
        area.center() - egui::vec2(0.0, side * 0.2 + 20.0),
        egui::vec2(side, side),
    );
    let painter = ui.painter();
    match cover {
        Some(cover) => {
            let [width, height] = cover.size();
            let fitted = video_view::fit(art, width as f32 / height.max(1) as f32);
            let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.add(
                egui::epaint::RectShape::filled(fitted, 10.0, Color32::WHITE)
                    .with_texture(cover.id(), uv),
            );
        }
        None => {
            painter.rect_filled(art, 14.0, style::PANEL_RAISED);
            crate::icons::paint(
                painter,
                Rect::from_center_size(art.center(), egui::vec2(side * 0.38, side * 0.38)),
                crate::icons::Icon::Music,
                style::accent_soft(),
            );
        }
    }
    let width = area.width() - 48.0;
    let below = art.bottom() + 22.0;
    let title_galley = painter.layout(title, egui::FontId::proportional(20.0), style::TEXT, width);
    let title_at = egui::pos2(area.center().x - title_galley.size().x / 2.0, below);
    let title_bottom = title_at.y + title_galley.size().y;
    painter.galley(title_at, title_galley, style::TEXT);
    if !byline.is_empty() {
        painter.text(
            egui::pos2(area.center().x, title_bottom + 6.0),
            egui::Align2::CENTER_TOP,
            byline,
            egui::FontId::proportional(14.5),
            style::TEXT_DIM,
        );
    }
}

fn paint_title(ui: &egui::Ui, area: Rect, name: &str) {
    let band = Rect::from_min_max(area.min, egui::pos2(area.right(), area.top() + 70.0));
    style::vertical_fade(
        ui,
        band,
        Color32::from_black_alpha(170),
        Color32::TRANSPARENT,
    );
    // Clipped short of the file buttons on the right.
    let room = Rect::from_min_max(band.min, egui::pos2(band.right() - 190.0, band.bottom()));
    ui.painter_at(room).text(
        area.left_top() + egui::vec2(22.0, 20.0),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(15.5),
        style::TEXT,
    );
}

/// Mouse wheel movement this frame in notches; trackpads count every 40 points as one.
fn wheel_notches(ctx: &egui::Context) -> f32 {
    ctx.input(|input| {
        input
            .events
            .iter()
            .map(|event| match event {
                egui::Event::MouseWheel { unit, delta, .. } => match unit {
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Page => delta.y * 3.0,
                    egui::MouseWheelUnit::Point => delta.y / 40.0,
                },
                _ => 0.0,
            })
            .sum()
    })
}

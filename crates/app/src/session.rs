use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use cut::Ticks;
use eframe::egui::{self, TextureHandle};
use playback::{LoadState, Player, PlayerOptions};
use thumbnails::{BoundedCache, Bucket, CoverArt, Thumbnails};

use crate::chapters::ChapterMark;
use crate::diagnostics::PlaybackLog;
use crate::seek_bar;

const THUMBNAIL_TEXTURES: usize = 48;

/// One open file: the player plus the previews that belong to it.
pub struct Session {
    pub player: Player,
    thumbnails: Option<Thumbnails>,
    textures: BoundedCache<Bucket, TextureHandle>,
    pub title_shown: bool,
    pub log: PlaybackLog,
    /// Filled in once the file has opened.
    pub chapters: Rc<[ChapterMark]>,
    cover: Cover,
}

/// An audio file's album art, read once the file has opened.
enum Cover {
    NotAsked,
    Loading(CoverArt),
    Ready(Option<TextureHandle>),
}

impl Session {
    pub fn open(path: PathBuf, options: PlayerOptions, now: Instant) -> Session {
        Session {
            player: Player::open(path, options, now),
            thumbnails: None,
            textures: BoundedCache::new(THUMBNAIL_TEXTURES),
            title_shown: false,
            log: PlaybackLog::default(),
            chapters: Rc::from([]),
            cover: Cover::NotAsked,
        }
    }

    /// Reads an audio file's cover art once it has opened. Returns whether it just arrived.
    pub fn poll_cover(&mut self, ctx: &egui::Context) -> bool {
        match &self.cover {
            Cover::NotAsked => {
                if let LoadState::Ready(opened) = self.player.state()
                    && opened.video.is_none()
                {
                    self.cover = Cover::Loading(CoverArt::load(self.player.path().to_path_buf()));
                }
                false
            }
            Cover::Loading(loading) => match loading.poll() {
                Some(art) => {
                    let texture = art
                        .map(|art| seek_bar::texture(ctx, "cover art", &std::sync::Arc::new(art)));
                    self.cover = Cover::Ready(texture);
                    true
                }
                None => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    false
                }
            },
            Cover::Ready(_) => false,
        }
    }

    pub fn cover(&self) -> Option<&TextureHandle> {
        match &self.cover {
            Cover::Ready(texture) => texture.as_ref(),
            Cover::NotAsked | Cover::Loading(_) => None,
        }
    }

    pub fn file_name(&self) -> String {
        self.player
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Starts the preview worker once the duration is known. Returns whether previews changed.
    pub fn poll_thumbnails(&mut self) -> bool {
        if self.thumbnails.is_none()
            && let LoadState::Ready(opened) = self.player.state()
            && opened.video.is_some()
            && let Some(duration) = opened.info.duration
        {
            self.thumbnails = Some(Thumbnails::open(self.player.path().to_path_buf(), duration));
        }
        self.thumbnails.as_mut().is_some_and(Thumbnails::poll)
    }

    /// The seek-bar preview texture for `at`, if decoded yet.
    pub fn thumbnail(&mut self, ctx: &egui::Context, at: Ticks) -> Option<TextureHandle> {
        let thumbnails = self.thumbnails.as_mut()?;
        let bucket = thumbnails.bucket(at);
        if let Some(texture) = self.textures.get(&bucket) {
            return Some(texture.clone());
        }
        let Some(image) = thumbnails.get(at) else {
            if thumbnails.is_waiting() {
                // While paused nothing else draws the preview when it arrives.
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
            return None;
        };
        let texture = seek_bar::texture(ctx, "thumbnail", &image);
        self.textures.insert(bucket, texture.clone());
        Some(texture)
    }
}

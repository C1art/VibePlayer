//! An audio file's cover art, read on a worker for the player.

use std::path::PathBuf;
use std::thread;

use crossbeam::channel::{self, Receiver, TryRecvError};
use media::RgbaImage;

/// Big enough to fill the player at most window sizes, small enough to read quickly.
const COVER_SIZE: u32 = 720;

pub struct CoverArt {
    result: Receiver<Option<RgbaImage>>,
}

impl CoverArt {
    pub fn load(path: PathBuf) -> CoverArt {
        let (sender, result) = channel::bounded(1);
        let _ = thread::Builder::new()
            .name("cover art".into())
            .spawn(move || {
                let art = media::cover_art(&path, COVER_SIZE).ok().flatten();
                let _ = sender.send(art);
            });
        CoverArt { result }
    }

    /// `Some` once read: the art, or `None` for a file without any (or that couldn't be read).
    pub fn poll(&self) -> Option<Option<RgbaImage>> {
        match self.result.try_recv() {
            Ok(art) => Some(art),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }
}

//! Saving the frame on screen as a PNG, decoded again at full size on a worker.

use std::path::{Path, PathBuf};
use std::thread;

use crossbeam::channel::{self, Receiver, TryRecvError};
use cut::{Crop, Ticks};
use media::{Rotation, ThumbnailExtractor};

/// What to save: the frame at `at` (player microseconds), turned and cropped like the editor
/// shows it.
pub struct SnapshotRequest {
    pub source: PathBuf,
    pub at: Ticks,
    pub turn: Rotation,
    /// Of the turned picture, `frame_size` pixels in size.
    pub crop: Option<(Crop, (u32, u32))>,
    /// The video's own folder when `None`.
    pub folder: Option<PathBuf>,
}

/// The snapshot being saved, if any.
#[derive(Default)]
pub struct Snapshots {
    pending: Option<Receiver<Result<PathBuf, String>>>,
}

impl Snapshots {
    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn start(&mut self, request: SnapshotRequest) {
        let (sender, receiver) = channel::bounded(1);
        thread::spawn(move || {
            let _ = sender.send(save(&request));
        });
        self.pending = Some(receiver);
    }

    /// The saved file, or why it couldn't be saved, once the worker is done.
    pub fn poll(&mut self) -> Option<Result<PathBuf, String>> {
        let result = match self.pending.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the worker stopped".to_owned()),
        };
        self.pending = None;
        Some(result)
    }
}

fn save(request: &SnapshotRequest) -> Result<PathBuf, String> {
    let mut extractor =
        ThumbnailExtractor::open(&request.source, u32::MAX).map_err(|e| e.to_string())?;
    let mut image = extractor
        .extract_exact(request.at)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no picture there".to_owned())?
        .turned(request.turn);
    if let Some((crop, frame_size)) = request.crop {
        image = image.cropped(crop.scaled(frame_size, (image.width, image.height)));
    }
    let png = media::encode_png(&image).map_err(|e| e.to_string())?;
    let folder = request
        .folder
        .clone()
        .or_else(|| request.source.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let path = ::export::unique_path(
        &folder.join(name(&request.source, request.at)),
        Path::exists,
    );
    std::fs::write(&path, png).map_err(|e| e.to_string())?;
    Ok(path)
}

/// `clip 1m23.456s.png`: the video's name and the frame's time, with no characters Windows
/// forbids.
fn name(source: &Path, at: Ticks) -> String {
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "frame".into());
    let millis = at.0.max(0) / 1_000;
    let (hours, minutes) = (millis / 3_600_000, millis / 60_000 % 60);
    let seconds = millis % 60_000;
    let time = if hours > 0 {
        format!(
            "{hours}h{minutes:02}m{:02}.{:03}s",
            seconds / 1000,
            seconds % 1000
        )
    } else {
        format!("{minutes}m{:02}.{:03}s", seconds / 1000, seconds % 1000)
    };
    format!("{stem} {time}.png")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_name_says_when_the_frame_is_without_colons() {
        let source = Path::new("/videos/trip.mp4");
        assert_eq!(name(source, Ticks(83_456_000)), "trip 1m23.456s.png");
        assert_eq!(name(source, Ticks(3_723_004_000)), "trip 1h02m03.004s.png");
    }
}

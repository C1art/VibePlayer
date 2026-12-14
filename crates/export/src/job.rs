use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crossbeam::channel::{self, Receiver};
use cut::{Crop, CutPlan, Ticks, VideoQuality};

use media::{AudioEdits, Speed};

use crate::ExportError;
use crate::naming::{numbered, temp_path};
use crate::remux::remux;
use crate::verify::verify;

#[derive(Clone, Debug)]
pub struct ExportRequest {
    pub source: PathBuf,
    /// With separate pieces, each is numbered after this name.
    pub output: PathBuf,
    /// The kept pieces in order; one for a plain trim.
    pub pieces: Vec<CutPlan>,
    pub layout: PieceLayout,
    /// Audio tracks without an edit are copied.
    pub audio: AudioEdits,
    pub video: VideoEdits,
}

/// Changes that re-encode the whole video. Without any, its packets are copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoEdits {
    /// Of the upright picture.
    pub crop: Option<Crop>,
    /// Applies to audio and subtitles too.
    pub speed: Speed,
    pub quality: VideoQuality,
}

impl Default for VideoEdits {
    fn default() -> VideoEdits {
        VideoEdits {
            crop: None,
            speed: Speed::NORMAL,
            quality: VideoQuality::default(),
        }
    }
}

impl VideoEdits {
    pub fn reencodes(&self) -> bool {
        self.crop.is_some() || self.speed != Speed::NORMAL
    }
}

/// How kept pieces come out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PieceLayout {
    /// One file, the pieces back to back.
    #[default]
    Joined,
    /// A file for each piece.
    Separate,
}

impl ExportRequest {
    /// The files this request writes.
    pub fn outputs(&self) -> Vec<PathBuf> {
        match self.layout {
            PieceLayout::Separate if self.pieces.len() > 1 => (1..=self.pieces.len())
                .map(|number| numbered(&self.output, number))
                .collect(),
            _ => vec![self.output.clone()],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportResult {
    /// Every file written, in order.
    pub outputs: Vec<PathBuf>,
    pub reencoded_audio: bool,
    /// Video frames re-encoded at the start by a smart cut.
    pub reencoded_frames: usize,
    /// The encoder that re-encoded the whole video (e.g. `h264_nvenc`), if it was.
    pub video_encoder: Option<&'static str>,
    /// Of everything written, in microseconds.
    pub duration: Ticks,
}

pub enum Progress {
    Working(f32),
    Done(Result<ExportResult, ExportError>),
}

/// An export running on its own thread.
pub struct ExportJob {
    progress: Receiver<Progress>,
    cancel: Arc<AtomicBool>,
    fraction: f32,
    worker: Option<thread::JoinHandle<()>>,
}

impl ExportJob {
    pub fn start(request: ExportRequest) -> ExportJob {
        let (sender, progress) = channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let spawned = thread::Builder::new().name("export".into()).spawn({
            let sender = sender.clone();
            move || {
                let report = |fraction| {
                    let _ = sender.send(Progress::Working(fraction));
                };
                let result = run(&request, &worker_cancel, &report);
                let _ = sender.send(Progress::Done(result));
            }
        });
        let worker = match spawned {
            Ok(worker) => Some(worker),
            Err(error) => {
                let _ = sender.send(Progress::Done(Err(ExportError::Io(error))));
                None
            }
        };
        ExportJob {
            progress,
            cancel,
            fraction: 0.0,
            worker,
        }
    }

    /// The latest progress, or the result once finished.
    pub fn poll(&mut self) -> Option<Result<ExportResult, ExportError>> {
        while let Ok(update) = self.progress.try_recv() {
            match update {
                Progress::Working(fraction) => self.fraction = fraction,
                Progress::Done(result) => return Some(result),
            }
        }
        None
    }

    pub fn fraction(&self) -> f32 {
        self.fraction
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Dropping a running job cancels it and waits for the worker to remove its temp file, which
/// takes no longer than one packet.
impl Drop for ExportJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Exports synchronously; [`ExportJob`] runs this on a worker.
pub fn run(
    request: &ExportRequest,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<ExportResult, ExportError> {
    let outputs = request.outputs();
    for output in &outputs {
        check_output(&request.source, output)?;
    }
    if outputs.len() == 1 {
        return write(request, &request.pieces, &outputs[0], cancel, progress);
    }
    let count = outputs.len() as f32;
    let mut result = ExportResult {
        outputs: Vec::new(),
        reencoded_audio: false,
        reencoded_frames: 0,
        video_encoder: None,
        duration: Ticks::ZERO,
    };
    for (number, (piece, output)) in request.pieces.iter().zip(&outputs).enumerate() {
        let report = |fraction: f32| progress((number as f32 + fraction) / count);
        let written = write(
            request,
            std::slice::from_ref(piece),
            output,
            cancel,
            &report,
        );
        let written = match written {
            Ok(written) => written,
            Err(error) => {
                // A half-finished set is no use; the pieces already written go too.
                for done in &result.outputs {
                    let _ = fs::remove_file(done);
                }
                return Err(error);
            }
        };
        result.outputs.extend(written.outputs);
        result.reencoded_audio |= written.reencoded_audio;
        result.reencoded_frames += written.reencoded_frames;
        result.video_encoder = result.video_encoder.or(written.video_encoder);
        result.duration = result.duration + written.duration;
    }
    Ok(result)
}

fn check_output(source: &Path, output: &Path) -> Result<(), ExportError> {
    if same_file(source, output) {
        return Err(ExportError::WouldOverwriteSource(output.to_path_buf()));
    }
    if output.exists() {
        return Err(ExportError::OutputExists(output.to_path_buf()));
    }
    // A leftover temp file opened as the source would be truncated by writing the temp.
    let temp = temp_path(output);
    if same_file(source, &temp) {
        return Err(ExportError::WouldOverwriteSource(temp));
    }
    Ok(())
}

/// Writes `pieces` into `output` through a temp file that is verified first.
fn write(
    request: &ExportRequest,
    pieces: &[CutPlan],
    output: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<ExportResult, ExportError> {
    let temp = temp_path(output);
    let result = remux(
        &request.source,
        &temp,
        pieces,
        &request.audio,
        &request.video,
        cancel,
        progress,
    )
    .and_then(|remuxed| {
        let duration = verify(&temp, remuxed.streams, remuxed.video, remuxed.duration)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(ExportError::Cancelled);
        }
        if output.exists() {
            return Err(ExportError::OutputExists(output.to_path_buf()));
        }
        fs::rename(&temp, output)?;
        Ok(ExportResult {
            outputs: vec![output.to_path_buf()],
            reencoded_audio: remuxed.reencoded_audio,
            reencoded_frames: remuxed.reencoded_frames,
            video_encoder: remuxed.video_encoder,
            duration,
        })
    });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

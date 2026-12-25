use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crossbeam::channel::{self, Receiver, TryRecvError};
use cut::{Crop, CutPlan, StreamIndex, Ticks, VideoQuality};

use media::{AudioEdits, Rotation, Speed, StreamInfo};

use crate::ExportError;
use crate::audio_format::AudioFormat;
use crate::naming::{numbered, temp_path};
use crate::remux::remux;
use crate::verify::verify;

#[derive(Clone, Debug)]
pub struct ExportRequest {
    pub source: PathBuf,
    /// With several files, each is numbered after this name.
    pub output: PathBuf,
    /// Each file's segments, written back to back; one file with one segment for a plain trim.
    pub files: Vec<Vec<Segment>>,
    /// Which audio tracks are left out and whether the rest are mixed into one. Gain and EQ
    /// come from each segment's levels instead.
    pub audio: AudioEdits,
    /// For files whose video is re-encoded.
    pub quality: VideoQuality,
    pub options: OutputOptions,
}

/// What comes out, and what is done to the export as a whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputOptions {
    pub kind: OutputKind,
    pub picture: PictureHandling,
    /// On top of the source's own turn. Copied video is only tagged with it.
    pub turn: Rotation,
    pub size: SizeLimit,
    /// Moves the audio later (positive) or earlier against the picture, in microseconds.
    pub audio_shift: Ticks,
    pub loudness: LoudnessChange,
    pub metadata: MetadataKeep,
    pub subtitles: SubtitleKeep,
    pub audio_format: AudioFormat,
}

/// What happens to the video when nothing done to it needs a re-encode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PictureHandling {
    #[default]
    Copy,
    /// For video whose packets can't stand in a cut or another file, such as a GIF's.
    Reencode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputKind {
    #[default]
    Video,
    /// The audio tracks alone; the segments are planned on one of them.
    AudioOnly,
    /// The cut-on video alone, as an animated GIF.
    Gif { frame_rate: u32, long_side: u32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SizeLimit {
    #[default]
    Original,
    /// Scaled down to this many lines on the shorter side ("720p").
    ShortSide(u32),
    /// Re-encoded at the bit rate that makes each file about this many bytes.
    FileSize(u64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoudnessChange {
    #[default]
    Keep,
    /// Every audio track brought to a common loudness, peaks kept from clipping.
    Normalize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MetadataKeep {
    #[default]
    Keep,
    /// Titles, dates, places, camera details and data tracks left out; languages kept.
    Strip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubtitleKeep {
    #[default]
    Keep,
    Drop,
}

impl OutputOptions {
    /// Whether the whole video is re-encoded whatever the pieces do.
    pub fn reencodes_video(&self) -> bool {
        self.size != SizeLimit::Original
            || self.picture == PictureHandling::Reencode
            || matches!(self.kind, OutputKind::Gif { .. })
    }

    /// The encoder `source` is re-encoded with, when a format is chosen.
    pub fn audio_encoder(&self, source: &StreamInfo) -> Option<&'static str> {
        self.audio_format.encoder(source)
    }

    /// Whether a track in `codec` has to be re-encoded to come out in the chosen format.
    pub fn converts_audio(&self, codec: &str) -> bool {
        !self.audio_format.holds(codec)
    }

    /// The bit rate for re-encoded audio whose source has `source`.
    pub fn audio_bit_rate(&self, source: Option<u64>) -> u64 {
        self.audio_format
            .bit_rate(source.unwrap_or(crate::remux::DEFAULT_AUDIO_BIT_RATE))
    }

    /// Whether every kept audio track is re-encoded whatever the pieces do.
    pub fn reencodes_audio(&self) -> bool {
        self.audio_shift != Ticks::ZERO || self.loudness == LoudnessChange::Normalize
    }
}

/// A stretch of the source and what is done to it. A file whose segments crop or change
/// speed has its whole video re-encoded; otherwise video packets are copied.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub plan: CutPlan,
    /// Of the upright picture. The first segment's sets the file's picture size; others are
    /// fitted inside it.
    pub crop: Option<Crop>,
    /// Applies to audio and subtitles too.
    pub speed: Speed,
    /// Gain and EQ over parts of the segment.
    pub levels: Vec<AudioSpan>,
}

/// Audio gain and EQ from `start` to `end`, in the segment plan's timebase.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSpan {
    pub start: Ticks,
    pub end: Ticks,
    pub edits: AudioEdits,
}

impl Segment {
    /// Cut as planned, with nothing else changed.
    pub fn plain(plan: CutPlan) -> Segment {
        Segment {
            plan,
            crop: None,
            speed: Speed::NORMAL,
            levels: Vec::new(),
        }
    }

    pub fn reencodes_video(&self) -> bool {
        self.crop.is_some() || self.speed != Speed::NORMAL
    }

    /// Whether the gain or EQ of `stream` changes anywhere in it.
    pub fn changes_level(&self, stream: StreamIndex) -> bool {
        self.levels
            .iter()
            .any(|span| span.edits.get(stream).reencodes())
    }
}

/// How kept pieces come out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PieceLayout {
    /// One file, the pieces back to back.
    #[default]
    Joined,
    /// A file for each run of neighbouring kept pieces.
    Separate,
}

impl ExportRequest {
    /// The files this request writes.
    pub fn outputs(&self) -> Vec<PathBuf> {
        if self.files.len() > 1 {
            (1..=self.files.len())
                .map(|number| numbered(&self.output, number))
                .collect()
        } else {
            vec![self.output.clone()]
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
    /// Subtitle tracks the output format can't carry.
    pub left_out_subtitles: usize,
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
        loop {
            match self.progress.try_recv() {
                Ok(Progress::Working(fraction)) => self.fraction = fraction,
                Ok(Progress::Done(result)) => return Some(result),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    let stopped = std::io::Error::other("the export stopped unexpectedly");
                    return Some(Err(ExportError::Io(stopped)));
                }
            }
        }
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
    if request.files.iter().all(Vec::is_empty) {
        return Err(cut::CutError::EmptyRange.into());
    }
    let outputs = request.outputs();
    for output in &outputs {
        check_output(&request.source, output)?;
    }
    if let [segments] = &request.files[..] {
        return write(request, segments, &outputs[0], cancel, progress);
    }
    let count = outputs.len() as f32;
    let mut result = ExportResult {
        outputs: Vec::new(),
        reencoded_audio: false,
        reencoded_frames: 0,
        video_encoder: None,
        duration: Ticks::ZERO,
        left_out_subtitles: 0,
    };
    for (number, (segments, output)) in request.files.iter().zip(&outputs).enumerate() {
        let report = |fraction: f32| progress((number as f32 + fraction) / count);
        let written = write(request, segments, output, cancel, &report);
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
        result.left_out_subtitles = result.left_out_subtitles.max(written.left_out_subtitles);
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
    segments: &[Segment],
    output: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<ExportResult, ExportError> {
    let temp = temp_path(output);
    let result = remux(request, &temp, segments, cancel, progress).and_then(|remuxed| {
        let duration = verify(
            &temp,
            remuxed.streams_with_packets..=remuxed.streams,
            remuxed.video,
            remuxed.duration,
        )?;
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
            left_out_subtitles: remuxed.left_out_subtitles,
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

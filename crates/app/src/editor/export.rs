//! Planning each kept stretch, and running the export.

use std::fmt;
use std::path::{Path, PathBuf};

use ::export::{AudioSpan, ExportJob, ExportRequest, PieceLayout, Segment};
use cut::{Crop, CutError, CutPlan, StreamIndex, Ticks, Timebase, TrimRequest};
use library::{OutputChoice, log};
use media::{AudioEdits, Speed};

use super::Editor;
use super::audio_edits::describe_audio;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanError {
    Cut(CutError),
    /// Every piece is dropped.
    NothingKept,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::Cut(error) => error.fmt(f),
            PlanError::NothingKept => f.write_str("every piece is dropped"),
        }
    }
}

/// Each file's segments, planned.
pub type Plans = Result<Vec<Vec<Segment>>, PlanError>;

/// Neighbouring kept pieces with the same crop and speed, in player microseconds; their
/// video is cut as one. Each piece's audio level is a span of it.
struct Stretch {
    start: Ticks,
    end: Ticks,
    crop: Option<Crop>,
    speed: Speed,
    levels: Vec<(Ticks, Ticks, AudioEdits)>,
}

/// Where one kept stretch really lands, in player microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CutView {
    pub requested: Ticks,
    pub start: Ticks,
    pub end: Ticks,
    /// A smart cut re-encodes from the start up to here.
    pub reencoded_until: Option<Ticks>,
    pub reencoded_frames: u32,
}

impl Editor {
    /// The kept pieces grouped into files (one unless saved separately), and each file into
    /// stretches cut as one.
    fn stretches(&self) -> Vec<Vec<Stretch>> {
        let separate = self.piece_layout() == PieceLayout::Separate;
        let mut files: Vec<Vec<Stretch>> = Vec::new();
        let mut last_end = None;
        for piece in self.pieces().into_iter().filter(|piece| piece.kept) {
            let follows = last_end == Some(piece.start);
            last_end = Some(piece.end);
            if files.is_empty() || (separate && !follows) {
                files.push(Vec::new());
            }
            let Some(file) = files.last_mut() else {
                continue;
            };
            let level = (piece.start, piece.end, piece.edits.audio.clone());
            match file.last_mut() {
                Some(last)
                    if follows
                        && last.crop == piece.edits.crop
                        && last.speed == piece.edits.speed =>
                {
                    last.end = piece.end;
                    last.levels.push(level);
                }
                _ => file.push(Stretch {
                    start: piece.start,
                    end: piece.end,
                    crop: piece.edits.crop,
                    speed: piece.edits.speed,
                    levels: vec![level],
                }),
            }
        }
        files
    }

    /// Some file starts after the source does, or joins stretches cut apart.
    pub(super) fn starts_later_or_joins(&self) -> bool {
        self.stretches().iter().any(|file| {
            file.len() > 1 || file.first().is_some_and(|first| first.start > Ticks::ZERO)
        })
    }

    /// Some file joins stretches cut apart, so its audio is re-encoded at the joins.
    pub fn joins_stretches(&self) -> bool {
        self.stretches().iter().any(|file| file.len() > 1)
    }

    /// Every file's segments planned, once every start's keyframe is known; `None` while
    /// looking.
    pub fn plans(&mut self) -> Option<Plans> {
        let files = self.stretches();
        if files.is_empty() {
            return Some(Err(PlanError::NothingKept));
        }
        if let Some(cut_on) = self.audio_cut_stream() {
            return Some(self.plan_audio(files, cut_on));
        }
        let starts: Vec<Ticks> = files
            .iter()
            .flatten()
            .map(|stretch| self.to_stream(stretch.start))
            .collect();
        let mut spans = self.keyframes.lookup(&starts)?.into_iter();
        let mut planned = Vec::with_capacity(files.len());
        for file in files {
            // A re-encode starts every piece exactly where asked; a smart head would be wasted.
            let reencoded = self.output_options().reencodes_video()
                || file
                    .iter()
                    .any(|stretch| stretch.crop.is_some() || stretch.speed != Speed::NORMAL);
            let smart = self.uses_smart_cut() && !reencoded;
            let mut segments = Vec::with_capacity(file.len());
            for stretch in file {
                let span = spans.next()?;
                let request = self.request(stretch.start, stretch.end);
                let plan = match (span.before, span.after) {
                    (None, Some(first)) => request.plan_from_first_keyframe(first),
                    _ if smart => request.plan_smart(span.before, span.after, &span.frame_times),
                    _ => request.plan(span.before),
                };
                let plan = match plan {
                    Ok(plan) => plan,
                    Err(error) => return Some(Err(PlanError::Cut(error))),
                };
                segments.push(self.segment(plan, stretch));
            }
            planned.push(segments);
        }
        Some(Ok(planned))
    }

    /// The audio track an audio-only export of a video is cut on: the first one kept.
    fn audio_cut_stream(&self) -> Option<(StreamIndex, Timebase)> {
        if self.audio_only || self.output_choice() != OutputChoice::AudioOnly {
            return None;
        }
        self.audio_streams
            .iter()
            .zip(&self.audio_timebases)
            .find(|(stream, _)| !self.state.tracks.get(**stream).is_removed())
            .map(|(stream, timebase)| (*stream, *timebase))
    }

    /// Every audio frame starts a lossless cut, so each piece starts where asked.
    fn plan_audio(&self, files: Vec<Vec<Stretch>>, cut_on: (StreamIndex, Timebase)) -> Plans {
        let (stream, timebase) = cut_on;
        let to_audio = |at: Ticks| (at + self.origin).rescale(Timebase::MICROS, timebase);
        files
            .into_iter()
            .map(|file| {
                file.into_iter()
                    .map(|stretch| {
                        let request = TrimRequest {
                            stream,
                            timebase,
                            start: to_audio(stretch.start),
                            end: to_audio(stretch.end),
                        };
                        let plan = request.plan(Some(request.start)).map_err(PlanError::Cut)?;
                        Ok(self.segment(plan, stretch))
                    })
                    .collect()
            })
            .collect()
    }

    /// A planned stretch with its crop, speed and audio levels, in the plan's timebase.
    fn segment(&self, plan: CutPlan, stretch: Stretch) -> Segment {
        let to_plan = |at: Ticks| (at + self.origin).rescale(Timebase::MICROS, plan.timebase);
        let mut levels: Vec<AudioSpan> = stretch
            .levels
            .into_iter()
            .map(|(start, end, edits)| AudioSpan {
                start: to_plan(start),
                end: to_plan(end),
                edits,
            })
            .collect();
        // Audio the cut keeps outside the asked range (back to a keyframe) takes the level of
        // the piece next to it.
        if let Some(first) = levels.first_mut() {
            first.start = first.start.min(plan.start);
        }
        if let Some(last) = levels.last_mut() {
            last.end = last.end.max(plan.end);
        }
        Segment {
            plan,
            crop: stretch.crop,
            speed: stretch.speed,
            levels,
        }
    }

    /// Where each segment really cuts, as the export will do it.
    pub fn cut_views(&self, files: &[Vec<Segment>]) -> Vec<CutView> {
        let whole_reencoded = self.output_options().reencodes_video();
        files
            .iter()
            .flat_map(|file| {
                let reencoded = whole_reencoded || file.iter().any(Segment::reencodes_video);
                file.iter().map(move |segment| (segment, reencoded))
            })
            .map(|(segment, reencoded)| {
                let plan = if reencoded {
                    segment.plan.exact()
                } else {
                    segment.plan
                };
                let smart = plan.reencode.filter(|head| head.frames > 0);
                let at =
                    |ticks: Ticks| ticks.rescale(plan.timebase, Timebase::MICROS) - self.origin;
                CutView {
                    requested: at(plan.requested_start),
                    start: at(plan.start),
                    end: at(plan.end),
                    reencoded_until: smart.map(|head| at(head.until)),
                    reencoded_frames: smart.map_or(0, |head| head.frames),
                }
            })
            .collect()
    }

    /// The save dialog is up.
    pub fn choosing_path(&self) -> bool {
        self.save_dialog.is_some()
    }

    pub fn is_exporting(&self) -> bool {
        self.export.is_some()
    }

    pub fn export_fraction(&self) -> f32 {
        self.export.as_ref().map_or(0.0, ExportJob::fraction)
    }

    /// Asks where to save, starting in `folder` (the source's own when `None`), or picks a
    /// free name there if there's no dialog.
    pub fn begin_export(&mut self, folder: Option<&Path>) {
        let mut suggested = ::export::suggested_output(&self.source, folder);
        if let Some(extension) = self.output_extension() {
            suggested.set_extension(extension);
        }
        let source_folder = self.source.parent().unwrap_or(Path::new("."));
        // The dialog's thread checks the folder and picks a free name; the disk could stall
        // the UI here.
        match crate::os::save_file_dialog(&suggested, source_folder) {
            Some(dialog) => self.save_dialog = Some(dialog),
            None => {
                let suggested = crate::os::in_existing_folder(&suggested, source_folder);
                self.export_to(::export::unique_path(&suggested, Path::exists));
            }
        }
    }

    fn export_to(&mut self, output: PathBuf) {
        let files = match self.plans() {
            Some(Ok(plans)) => plans,
            Some(Err(error)) => {
                self.result = Some(Err(capitalized(&error.to_string())));
                return;
            }
            None => {
                self.result = Some(Err("Still finding the keyframes; try again".into()));
                return;
            }
        };
        self.result = None;
        let described: Vec<String> = files
            .iter()
            .map(|file| {
                let segments: Vec<String> = file
                    .iter()
                    .map(|segment| {
                        format!(
                            "{}..{} crop {:?} speed {}% smart {} levels {}",
                            segment.plan.start.0,
                            segment.plan.end.0,
                            segment.crop,
                            segment.speed.percent(),
                            segment.plan.reencode.map_or(0, |head| head.frames),
                            segment
                                .levels
                                .iter()
                                .map(|span| describe_audio(&span.edits))
                                .collect::<Vec<_>>()
                                .join(" / ")
                        )
                    })
                    .collect();
                format!("[{}]", segments.join(", "))
            })
            .collect();
        log::info(format!(
            "exporting {} to {}: stream {}, files {}, tracks {}",
            self.source.display(),
            output.display(),
            self.stream.0,
            described.join(" "),
            describe_audio(&self.state.tracks)
        ));
        self.export = Some(ExportJob::start(ExportRequest {
            source: self.source.clone(),
            output,
            files,
            audio: self.state.tracks.clone(),
            quality: self.quality,
            options: self.output_options(),
        }));
    }

    pub fn cancel_export(&mut self) {
        if let Some(job) = &self.export {
            job.cancel();
        }
    }

    /// Advances the save dialog and the running export. Returns whether anything changed.
    pub(super) fn poll_export(&mut self) -> bool {
        let mut changed = false;
        if let Some(dialog) = &self.save_dialog
            && let Some(choice) = dialog.poll()
        {
            self.save_dialog = None;
            if let Some(path) = choice {
                self.export_to(path);
            }
            changed = true;
        }
        if let Some(job) = &mut self.export {
            changed = true;
            if let Some(result) = job.poll() {
                match &result {
                    Ok(done) => log::info(format!(
                        "exported {} file(s): {:.2} s, {} frames re-encoded at cuts, video \
                         encoder {:?}",
                        done.outputs.len(),
                        done.duration.0 as f64 / 1e6,
                        done.reencoded_frames,
                        done.video_encoder
                    )),
                    Err(error) => log::error(format!("export failed: {error}")),
                }
                self.export = None;
                self.result = Some(result.map_err(|error| error.to_string()));
            }
        }
        changed
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

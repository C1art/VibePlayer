//! Planning each kept stretch, and running the export.

use std::fmt;
use std::path::{Path, PathBuf};

use ::export::{ExportJob, ExportRequest};
use cut::{CutError, CutPlan, Ticks};
use library::log;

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

pub type Plans = Result<Vec<CutPlan>, PlanError>;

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
    /// One plan per kept stretch, once every start's keyframe is known; `None` while looking.
    pub fn plans(&mut self) -> Option<Plans> {
        let requests: Vec<_> = self
            .kept_ranges()
            .into_iter()
            .map(|(start, end)| self.request(start, end))
            .collect();
        if requests.is_empty() {
            return Some(Err(PlanError::NothingKept));
        }
        let starts: Vec<Ticks> = requests.iter().map(|request| request.start).collect();
        let spans = self.keyframes.lookup(&starts)?;
        // A re-encode starts every piece exactly where asked; a smart head would be wasted.
        let smart = self.uses_smart_cut() && !self.reencodes();
        let plans =
            requests
                .iter()
                .zip(spans)
                .map(|(request, span)| match (span.before, span.after) {
                    (None, Some(first)) => request.plan_from_first_keyframe(first),
                    _ if smart => request.plan_smart(span.before, span.after, &span.frame_times),
                    _ => request.plan(span.before),
                });
        Some(plans.collect::<Result<_, _>>().map_err(PlanError::Cut))
    }

    /// Where each plan really cuts, as the export will do it.
    pub fn cut_views(&self, plans: &[CutPlan]) -> Vec<CutView> {
        plans
            .iter()
            .map(|plan| {
                let plan = if self.reencodes() {
                    plan.exact()
                } else {
                    *plan
                };
                let smart = plan.reencode.filter(|head| head.frames > 0);
                CutView {
                    requested: self.to_position(plan.requested_start),
                    start: self.to_position(plan.start),
                    end: self.to_position(plan.end),
                    reencoded_until: smart.map(|head| self.to_position(head.until)),
                    reencoded_frames: smart.map_or(0, |head| head.frames),
                }
            })
            .collect()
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
        let suggested = ::export::suggested_output(&self.source, folder);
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
        let pieces = match self.plans() {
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
        let ranges: Vec<String> = pieces
            .iter()
            .map(|plan| format!("{}..{}", plan.start.0, plan.end.0))
            .collect();
        let video = self.video_edits();
        log::info(format!(
            "exporting {} to {}: ticks {} of stream {}, {:?}, smart cut {}, crop {:?}, \
             speed {}%, audio {}",
            self.source.display(),
            output.display(),
            ranges.join(", "),
            self.stream.0,
            self.piece_layout(),
            pieces
                .iter()
                .filter_map(|plan| plan.reencode)
                .map(|head| head.frames)
                .sum::<u32>(),
            video.crop,
            video.speed.percent(),
            describe_audio(&self.audio)
        ));
        self.export = Some(ExportJob::start(ExportRequest {
            source: self.source.clone(),
            output,
            pieces,
            layout: self.piece_layout(),
            video,
            audio: self.audio.clone(),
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

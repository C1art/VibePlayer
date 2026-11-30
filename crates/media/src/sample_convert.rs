//! Shapes mixed `f32` samples into the frames an audio encoder takes.

use std::fmt::Write;
use std::mem;

use cut::Ticks;

use crate::AudioTarget;
use crate::MediaError;
use crate::audio::AudioFrame;
use crate::ffi::{FilterGraph, FilterMedia, Frame, Received};

/// Turns interleaved `f32` samples at an encoder's rate and layout into its sample format and
/// frame size.
pub struct SampleConverter {
    graph: FilterGraph,
    target: AudioTarget,
    filtered: Frame,
}

impl SampleConverter {
    pub fn new(target: &AudioTarget) -> Result<SampleConverter, MediaError> {
        let rate = target.sample_rate.max(1);
        let source_args = format!(
            "time_base=1/{rate}:sample_rate={rate}:sample_fmt=flt:channel_layout={}",
            target.layout
        );
        let mut description = String::new();
        let _ = write!(
            description,
            "aformat=sample_fmts={}:sample_rates={rate}:channel_layouts={}",
            target.sample_format, target.layout
        );
        let mut graph = FilterGraph::new(FilterMedia::Audio, &source_args, &description)?;
        if let Some(size) = target.frame_size {
            graph.set_sink_frame_size(size);
        }
        Ok(SampleConverter {
            graph,
            target: target.clone(),
            filtered: Frame::new()?,
        })
    }

    /// Adds samples whose first one is sample number `first_sample` of the output.
    pub fn push(&mut self, samples: &[f32], first_sample: i64) -> Result<(), MediaError> {
        let frame = Frame::audio_f32(
            samples,
            self.target.sample_rate,
            &self.target.layout,
            Ticks(first_sample),
        )?;
        self.graph.push(Some(&frame))
    }

    /// No more samples are coming; the last, possibly short, frame can come out.
    pub fn finish(&mut self) -> Result<(), MediaError> {
        self.graph.push(None)
    }

    /// The next frame for the encoder, stamped in samples, if one is ready.
    pub fn pull(&mut self) -> Result<Option<AudioFrame>, MediaError> {
        match self.graph.pull(&mut self.filtered)? {
            Received::Output => {
                // The frame keeps its own stamp in samples; `AudioFrame::pts` is for
                // microseconds on the media timeline, which this audio no longer has.
                let frame = mem::replace(&mut self.filtered, Frame::new()?);
                Ok(Some(AudioFrame::from_frame(frame, None)))
            }
            Received::Again | Received::Eof => Ok(None),
        }
    }
}

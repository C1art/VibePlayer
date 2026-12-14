//! How loud audio is (EBU R128 integrated loudness) and its sample peak, for evening out a
//! clip's loudness on export.

use crate::ffi::{FilterGraph, FilterMedia, Frame, Received};
use crate::{AudioFrame, AudioTarget, Decibels, MediaError};

/// Where normalized audio lands: the level streaming services play music and video at.
const TARGET_LUFS: f64 = -14.0;
/// Highest a normalized sample may reach, in dBFS, leaving room for lossy encoding.
const PEAK_CEILING_DB: f64 = -1.0;
/// The most normalization raises or lowers a clip, so near-silence isn't blown up to noise.
const MAX_CHANGE_DB: f64 = 20.0;
/// Quieter than this counts as silence, which normalization leaves alone.
const SILENCE_LUFS: f64 = -60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    /// `None` when there was too little sound to measure.
    pub integrated_lufs: Option<f64>,
    /// The loudest sample, in dBFS.
    pub peak_db: f64,
}

impl Loudness {
    /// The gain that brings the audio to the target loudness without its peaks clipping.
    pub fn normalizing_gain(&self) -> Decibels {
        let Some(loudness) = self.integrated_lufs.filter(|lufs| *lufs > SILENCE_LUFS) else {
            return Decibels(0);
        };
        let gain = (TARGET_LUFS - loudness)
            .min(PEAK_CEILING_DB - self.peak_db)
            .clamp(-MAX_CHANGE_DB, MAX_CHANGE_DB);
        Decibels((gain * 10.0).round() as i16)
    }
}

/// Measures interleaved `f32` audio pushed through it.
pub struct LoudnessMeter {
    graph: FilterGraph,
    filtered: Frame,
    sample_rate: u32,
    layout: String,
    next_pts: i64,
    peak: f32,
    integrated: Option<f64>,
}

impl LoudnessMeter {
    /// For frames in `target`, which must be interleaved `f32` (`flt`).
    pub fn new(target: &AudioTarget) -> Result<LoudnessMeter, MediaError> {
        crate::init();
        let args = format!(
            "time_base=1/{rate}:sample_rate={rate}:sample_fmt=flt:channel_layout={}",
            target.layout,
            rate = target.sample_rate.max(1),
        );
        Ok(LoudnessMeter {
            graph: FilterGraph::new(FilterMedia::Audio, &args, "ebur128=metadata=1")?,
            filtered: Frame::new()?,
            sample_rate: target.sample_rate.max(1),
            layout: target.layout.clone(),
            next_pts: 0,
            peak: 0.0,
            integrated: None,
        })
    }

    pub fn push(&mut self, frame: &AudioFrame) -> Result<(), MediaError> {
        self.push_samples(frame.samples())
    }

    fn push_samples(&mut self, samples: &[f32]) -> Result<(), MediaError> {
        self.peak = samples
            .iter()
            .fold(self.peak, |peak, sample| peak.max(sample.abs()));
        let frame = Frame::audio_f32(
            samples,
            self.sample_rate,
            &self.layout,
            cut::Ticks(self.next_pts),
        )?;
        self.next_pts += frame.sample_count() as i64;
        self.graph.push(Some(&frame))?;
        self.drain()
    }

    pub fn finish(mut self) -> Result<Loudness, MediaError> {
        self.graph.push(None)?;
        self.drain()?;
        let peak_db = if self.peak > 0.0 {
            20.0 * f64::from(self.peak).log10()
        } else {
            f64::NEG_INFINITY
        };
        Ok(Loudness {
            integrated_lufs: self.integrated,
            peak_db,
        })
    }

    fn drain(&mut self) -> Result<(), MediaError> {
        while self.graph.pull(&mut self.filtered)? == Received::Output {
            if let Some(value) = self.filtered.metadata(c"lavfi.r128.I")
                && let Ok(lufs) = value.trim().parse::<f64>()
                && lufs.is_finite()
            {
                self.integrated = Some(lufs);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_tone_is_measured_and_raised_to_the_target() {
        let target = AudioTarget::playback(48_000, 2);
        let mut meter = LoudnessMeter::new(&target).expect("meter");
        // A 1 kHz tone at −20 dBFS in both channels reads −20 LUFS (EBU Tech 3341).
        let samples: Vec<f32> = (0..48_000 * 3)
            .flat_map(|n| {
                let value = 0.1 * (2.0 * std::f32::consts::PI * 1000.0 * n as f32 / 48_000.0).sin();
                [value, value]
            })
            .collect();
        for chunk in samples.chunks(2 * 1024) {
            meter.push_samples(chunk).expect("push");
        }
        let loudness = meter.finish().expect("finish");
        let lufs = loudness.integrated_lufs.expect("measured");
        assert!((lufs + 20.0).abs() < 0.3, "measured {lufs} LUFS");
        // Raising it 6 dB peaks at −14 dBFS, under the ceiling.
        let gain = f64::from(loudness.normalizing_gain().0) / 10.0;
        assert!((gain - (-14.0 - lufs)).abs() < 0.11, "gain {gain}");
    }

    #[test]
    fn normalizing_stops_short_of_clipping_and_leaves_silence_alone() {
        let loud_peaks = Loudness {
            integrated_lufs: Some(-24.0),
            peak_db: -3.0,
        };
        assert_eq!(loud_peaks.normalizing_gain(), Decibels(20));
        let silence = Loudness {
            integrated_lufs: Some(-70.0),
            peak_db: f64::NEG_INFINITY,
        };
        assert_eq!(silence.normalizing_gain(), Decibels(0));
    }
}

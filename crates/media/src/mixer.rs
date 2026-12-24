//! Sums the decoded audio of several tracks, lined up by their timestamps.

use std::collections::VecDeque;

use crate::Speed;
use cut::{SampleRate, Ticks};

/// Frames mixed and handed out at most per call.
const MAX_CHUNK_FRAMES: usize = 4096;

/// Where output frame `frame` sits on the media timeline; frames advance at `speed`.
#[derive(Clone, Copy, Debug)]
struct Base {
    frame: i64,
    pts: Ticks,
    speed: Speed,
}

/// Samples without a break in them.
struct Run {
    /// Output frame index of the first one.
    start: i64,
    samples: Vec<f32>,
}

#[derive(Default)]
struct Track {
    /// In order; the silence between them takes no memory, however long it is.
    runs: VecDeque<Run>,
    /// Where this track's samples so far end, whether or not they were handed out yet.
    end: i64,
    seen: bool,
    ended: bool,
    weight: f32,
}

/// MixedAudio audio ready for the device.
#[derive(Debug, PartialEq)]
pub struct MixedAudio {
    /// Media time of the first frame, in microseconds.
    pub pts: Ticks,
    /// Interleaved samples.
    pub samples: Vec<f32>,
}

pub struct AudioMixer {
    channels: usize,
    rate: i64,
    tracks: Vec<Track>,
    base: Option<Base>,
    /// The next output frame to hand out.
    cursor: i64,
}

impl AudioMixer {
    pub fn new(channels: u16, rate: SampleRate, tracks: usize) -> AudioMixer {
        let mut mixer = AudioMixer {
            channels: usize::from(channels.max(1)),
            rate: i64::from(rate.0.max(1)),
            tracks: Vec::new(),
            base: None,
            cursor: 0,
        };
        mixer.set_track_count(tracks);
        mixer
    }

    /// Starts over with `tracks` empty tracks, all at full weight.
    pub fn set_track_count(&mut self, tracks: usize) {
        self.tracks = (0..tracks)
            .map(|_| Track {
                weight: 1.0,
                ..Track::default()
            })
            .collect();
        self.reset();
    }

    /// Forgets everything buffered, e.g. after a seek.
    pub fn reset(&mut self) {
        for track in &mut self.tracks {
            track.runs.clear();
            track.end = 0;
            track.seen = false;
            track.ended = false;
        }
        self.base = None;
        self.cursor = 0;
    }

    /// How loud each track is in the mix, 0 to 1. A silent track still keeps time.
    pub fn set_weight(&mut self, track: usize, weight: f32) {
        if let Some(track) = self.tracks.get_mut(track) {
            track.weight = weight;
        }
    }

    /// Adds `samples` of `track` that start at media time `pts` and were stretched to `speed`.
    pub fn push(&mut self, track: usize, pts: Ticks, samples: &[f32], speed: Speed) {
        let base = self.base_for(pts, speed);
        let position = self.frame_at(base, pts);
        let channels = self.channels;
        let tolerance = self.rate / 100;
        let cursor = self.cursor;
        let Some(buffer) = self.tracks.get_mut(track) else {
            return;
        };
        let (mut position, mut samples) = (position, samples);
        if buffer.seen {
            if position < buffer.end - self.rate {
                // The timestamps went back: what was stamped after this point was wrong.
                buffer.forget_from(position.max(cursor), channels);
            }
            let end = buffer.end;
            if position < end - tolerance {
                // Overlaps what came before; keep the earlier samples.
                let overlap = frames_to_samples(end - position, channels).min(samples.len());
                samples = &samples[overlap..];
                position = end;
            } else if position <= end + tolerance {
                // Timestamps are often rounded (to milliseconds, by some muxers) while the
                // samples run on without a break: play them back to back, never dropping or
                // adding any.
                position = end;
            }
        }
        buffer.seen = true;
        buffer.end = position + (samples.len() / channels) as i64;
        // Samples from before the cursor were already handed out (as silence, for this track).
        let late = frames_to_samples(cursor - position, channels).min(samples.len());
        if late < samples.len() {
            buffer.runs.push_back(Run {
                start: position.max(cursor),
                samples: samples[late..].to_vec(),
            });
        }
    }

    /// Marks every track as ended, so whatever is buffered can be handed out.
    pub fn finish(&mut self) {
        for track in &mut self.tracks {
            track.ended = true;
        }
    }

    /// Mixes and hands out what every track has reached, up to a chunk at a time. A track
    /// holds the others back by at most `lag_limit`; past that, its missing part plays as
    /// silence.
    pub fn pop(&mut self, lag_limit: Ticks) -> Option<MixedAudio> {
        let base = self.base?;
        let channels = self.channels;
        let ends: Vec<(i64, bool)> = self
            .tracks
            .iter()
            .map(|track| {
                let end = if track.seen { track.end } else { self.cursor };
                (end, track.ended)
            })
            .collect();
        let furthest = ends.iter().map(|(end, _)| *end).max()?;
        let lag = lag_limit.0.saturating_mul(self.rate) / 1_000_000;
        let ready = ends
            .iter()
            .filter(|(_, ended)| !ended)
            .map(|(end, _)| (*end).max(furthest - lag))
            .min()
            .unwrap_or(furthest);
        let frames = (ready - self.cursor).clamp(0, MAX_CHUNK_FRAMES as i64) as usize;
        if frames == 0 {
            return None;
        }
        let mut mixed = vec![0.0f32; frames * channels];
        let until = self.cursor + frames as i64;
        for track in &mut self.tracks {
            while let Some(run) = track.runs.front() {
                let run_end = run.start + (run.samples.len() / channels) as i64;
                if run.start >= until {
                    break;
                }
                if track.weight > 0.0 && run_end > self.cursor {
                    let into = frames_to_samples(run.start - self.cursor, channels);
                    let used = frames_to_samples(self.cursor - run.start, channels);
                    for (out, sample) in mixed[into..].iter_mut().zip(&run.samples[used..]) {
                        *out += sample * track.weight;
                    }
                }
                if run_end > until {
                    break;
                }
                track.runs.pop_front();
            }
        }
        for sample in &mut mixed {
            *sample = sample.clamp(-1.0, 1.0);
        }
        let pts = self.pts_at(base, self.cursor);
        self.cursor += frames as i64;
        Some(MixedAudio {
            pts,
            samples: mixed,
        })
    }

    /// The timeline mapping, started at the first samples and restarted at the cursor when
    /// the speed changes.
    fn base_for(&mut self, pts: Ticks, speed: Speed) -> Base {
        let base = match self.base {
            None => Base {
                frame: self.cursor,
                pts,
                speed,
            },
            Some(base) if base.speed != speed => Base {
                frame: self.cursor,
                pts: self.pts_at(base, self.cursor),
                speed,
            },
            Some(base) => base,
        };
        self.base = Some(base);
        base
    }

    fn frame_at(&self, base: Base, pts: Ticks) -> i64 {
        let wall = base.speed.media_to_wall(pts - base.pts);
        base.frame + rounded_div(i128::from(wall.0) * i128::from(self.rate), 1_000_000)
    }

    fn pts_at(&self, base: Base, frame: i64) -> Ticks {
        let wall = rounded_div(
            i128::from(frame - base.frame) * 1_000_000,
            i128::from(self.rate),
        );
        base.pts + base.speed.wall_to_media(Ticks(wall))
    }
}

impl Track {
    /// Drops the samples from output frame `position` on.
    fn forget_from(&mut self, position: i64, channels: usize) {
        while let Some(run) = self.runs.back_mut() {
            if run.start < position {
                let kept = frames_to_samples(position - run.start, channels);
                run.samples.truncate(kept);
                break;
            }
            self.runs.pop_back();
        }
        self.end = self.runs.back().map_or(position, |run| {
            run.start + (run.samples.len() / channels) as i64
        });
    }
}

/// How many interleaved samples `frames` make; none when negative.
fn frames_to_samples(frames: i64, channels: usize) -> usize {
    usize::try_from(frames).unwrap_or(0) * channels
}

fn rounded_div(value: i128, divisor: i128) -> i64 {
    let half = divisor / 2;
    let rounded = if value >= 0 {
        (value + half) / divisor
    } else {
        (value - half) / divisor
    };
    i64::try_from(rounded).unwrap_or(if value >= 0 { i64::MAX } else { i64::MIN })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAG: Ticks = Ticks(1_000_000);

    /// Mono at 1 kHz, so one frame is a millisecond.
    fn mixer(tracks: usize) -> AudioMixer {
        AudioMixer::new(1, SampleRate(1000), tracks)
    }

    fn millis(ms: i64) -> Ticks {
        Ticks(ms * 1000)
    }

    fn drain(mixer: &mut AudioMixer) -> Vec<f32> {
        let mut out = Vec::new();
        while let Some(mixed) = mixer.pop(LAG) {
            out.extend(mixed.samples);
        }
        out
    }

    #[test]
    fn overlapping_tracks_are_summed_sample_by_sample() {
        let mut mixer = mixer(2);
        mixer.push(0, millis(0), &[0.25; 10], Speed::NORMAL);
        mixer.push(1, millis(0), &[0.5; 10], Speed::NORMAL);
        assert_eq!(drain(&mut mixer), vec![0.75; 10]);
    }

    #[test]
    fn output_waits_for_the_track_that_is_behind() {
        let mut mixer = mixer(2);
        mixer.push(0, millis(0), &[0.25; 10], Speed::NORMAL);
        mixer.push(1, millis(0), &[0.5; 4], Speed::NORMAL);
        let first = mixer.pop(LAG).unwrap();
        assert_eq!(first.samples, vec![0.75; 4]);
        assert_eq!(mixer.pop(LAG), None);
        mixer.push(1, millis(4), &[0.5; 6], Speed::NORMAL);
        let second = mixer.pop(LAG).unwrap();
        assert_eq!(second.pts, millis(4));
        assert_eq!(second.samples, vec![0.75; 6]);
    }

    #[test]
    fn a_track_that_starts_later_is_silent_until_then() {
        let mut mixer = mixer(2);
        mixer.push(0, millis(0), &[0.25; 10], Speed::NORMAL);
        mixer.push(1, millis(6), &[0.5; 4], Speed::NORMAL);
        let mut expected = vec![0.25; 6];
        expected.extend([0.75; 4]);
        assert_eq!(drain(&mut mixer), expected);
    }

    #[test]
    fn a_track_starting_after_the_mixed_stretch_is_kept_for_later() {
        let mut mixer = mixer(2);
        mixer.push(0, millis(0), &[0.25; 4], Speed::NORMAL);
        mixer.push(1, millis(6), &[0.5; 4], Speed::NORMAL);
        assert_eq!(mixer.pop(LAG).unwrap().samples, vec![0.25; 4]);
        mixer.push(0, millis(4), &[0.25; 6], Speed::NORMAL);
        let mut expected = vec![0.25; 2];
        expected.extend([0.75; 4]);
        assert_eq!(drain(&mut mixer), expected);
    }

    #[test]
    fn a_track_far_behind_does_not_hold_the_others_back() {
        let mut mixer = mixer(2);
        mixer.push(0, millis(0), &[0.25; 1500], Speed::NORMAL);
        let out = drain(&mut mixer);
        assert_eq!(out.len(), 500);
        assert!(out.iter().all(|&s| s == 0.25));
    }

    #[test]
    fn timestamps_a_little_off_still_play_back_to_back() {
        // Muxers that round audio timestamps to milliseconds stamp 1024-sample AAC frames
        // 21, 21 and 22 ms apart; the samples themselves run on without gaps or overlaps.
        let mut mixer = mixer(1);
        mixer.push(0, millis(0), &[0.25; 10], Speed::NORMAL);
        let mut out = drain(&mut mixer);
        mixer.push(0, millis(9), &[0.25; 10], Speed::NORMAL);
        out.extend(drain(&mut mixer));
        mixer.push(0, millis(21), &[0.25; 10], Speed::NORMAL);
        mixer.finish();
        out.extend(drain(&mut mixer));
        assert_eq!(out, vec![0.25; 30]);
    }

    #[test]
    fn a_gap_inside_a_track_plays_as_silence() {
        let mut mixer = mixer(1);
        mixer.push(0, millis(0), &[0.5; 5], Speed::NORMAL);
        mixer.push(0, millis(20), &[0.5; 5], Speed::NORMAL);
        mixer.finish();
        let out = drain(&mut mixer);
        assert_eq!(out.len(), 25);
        assert!(out[5..20].iter().all(|&s| s == 0.0));
        assert!(out[20..].iter().all(|&s| s == 0.5));
    }

    #[test]
    fn a_timestamp_far_ahead_does_not_silence_what_follows() {
        let mut mixer = mixer(1);
        mixer.push(0, millis(0), &[0.5; 5], Speed::NORMAL);
        mixer.push(0, millis(9_000_000_000), &[0.5; 5], Speed::NORMAL);
        mixer.push(0, millis(5), &[0.25; 5], Speed::NORMAL);
        let mut expected = vec![0.5; 5];
        expected.extend([0.25; 5]);
        assert_eq!(drain(&mut mixer), expected);
    }

    #[test]
    fn finishing_hands_out_whatever_is_left() {
        let mut mixer = mixer(2);
        mixer.push(0, millis(0), &[0.25; 10], Speed::NORMAL);
        mixer.push(1, millis(0), &[0.5; 4], Speed::NORMAL);
        drain(&mut mixer);
        mixer.finish();
        assert_eq!(drain(&mut mixer), vec![0.25; 6]);
    }

    #[test]
    fn a_zero_weight_track_is_silent_but_still_keeps_time() {
        let mut mixer = mixer(2);
        mixer.set_weight(1, 0.0);
        mixer.push(0, millis(0), &[0.25; 10], Speed::NORMAL);
        mixer.push(1, millis(0), &[0.5; 4], Speed::NORMAL);
        assert_eq!(drain(&mut mixer), vec![0.25; 4]);
    }

    #[test]
    fn the_sum_is_kept_within_full_scale() {
        let mut mixer = mixer(2);
        mixer.push(0, millis(0), &[0.75; 3], Speed::NORMAL);
        mixer.push(1, millis(0), &[-0.75, 0.75, 0.0], Speed::NORMAL);
        assert_eq!(drain(&mut mixer), vec![0.0, 1.0, 0.75]);
    }

    #[test]
    fn at_double_speed_a_frame_covers_twice_the_media_time() {
        let fast = Speed::from_percent(200);
        let mut mixer = mixer(2);
        mixer.push(0, millis(0), &[0.25; 10], fast);
        mixer.push(1, millis(0), &[0.5; 5], fast);
        mixer.push(1, millis(10), &[0.5; 5], fast);
        let first = mixer.pop(LAG).unwrap();
        assert_eq!(first.samples, vec![0.75; 10]);
        mixer.push(0, millis(20), &[0.25; 2], fast);
        mixer.push(1, millis(20), &[0.5; 2], fast);
        assert_eq!(mixer.pop(LAG).unwrap().pts, millis(20));
    }
}

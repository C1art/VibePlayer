//! The bit rate that makes a re-encoded file come out about a given size.

use std::path::Path;

use cut::{CutPlan, StreamIndex, Ticks, Timebase};
use media::{Demuxer, Packet};

/// The container's own bytes (indexes, headers), kept out of the budget.
const CONTAINER_SHARE: f64 = 0.03;
/// Below this the picture falls apart; the file comes out bigger instead.
pub const MIN_VIDEO_BIT_RATE: u64 = 100_000;

/// Video bits a second for a file of `bytes` lasting `duration` (microseconds), next to
/// `audio_bit_rate` bits a second of audio. Never below [`MIN_VIDEO_BIT_RATE`].
pub fn video_bit_rate_for(bytes: u64, duration: Ticks, audio_bit_rate: u64) -> u64 {
    let seconds = duration.0.max(1) as f64 / 1_000_000.0;
    let total = bytes as f64 * 8.0 * (1.0 - CONTAINER_SHARE) / seconds;
    (total as u64)
        .saturating_sub(audio_bit_rate)
        .max(MIN_VIDEO_BIT_RATE)
}

/// How much of a track is read to learn its bit rate.
const MEASURED: Ticks = Ticks(20_000_000);

/// The bit rate of `stream` over the start of `plan`, from its packets.
pub fn measured_bit_rate(source: &Path, stream: StreamIndex, plan: &CutPlan) -> Option<u64> {
    let mut demuxer = Demuxer::open(source).ok()?;
    let timebase = demuxer.timebase(stream)?;
    demuxer.select_streams(&[stream]);
    let start = plan.start.rescale(plan.timebase, timebase);
    demuxer.seek_stream(stream, start).ok()?;
    let until = start + MEASURED.rescale(Timebase::MICROS, timebase);
    let mut packet = Packet::new().ok()?;
    let (mut bytes, mut first, mut last) = (0u64, None, start);
    while demuxer.read(&mut packet).ok()? {
        let Some(pts) = packet.pts() else {
            continue;
        };
        if pts >= until {
            break;
        }
        first.get_or_insert(pts);
        last = last.max(pts + packet.duration());
        bytes += packet.data().len() as u64;
    }
    let seconds = (last - first?).display_seconds(timebase);
    (seconds > 0.0).then_some((bytes as f64 * 8.0 / seconds) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_left_after_audio_and_container_goes_to_the_video() {
        // 10 MB over 100 s is 800 kb/s; 3% container, 128 kb/s audio.
        let rate = video_bit_rate_for(10_000_000, Ticks(100_000_000), 128_000);
        assert_eq!(rate, 776_000 - 128_000);
        // Too small a file for its length still gets a watchable picture.
        let starved = video_bit_rate_for(1_000_000, Ticks(600_000_000), 128_000);
        assert_eq!(starved, MIN_VIDEO_BIT_RATE);
    }
}

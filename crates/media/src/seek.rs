//! Seeking to a keyframe in formats whose own seek doesn't promise one.

use cut::{StreamIndex, Ticks, Timebase};

use crate::{Demuxer, MediaError, Packet};

/// How far back each try starts looking for a keyframe. A keyframe followed by B-frames
/// decodes before it shows, so even a try that starts just before one can miss it.
const LOOK_BACK: [Ticks; 4] = [
    Ticks(1_000_000),
    Ticks(5_000_000),
    Ticks(20_000_000),
    Ticks(80_000_000),
];
/// How long after it is decoded a keyframe without a presentation time (AVI, MPEG program
/// streams) may show.
const UNSTAMPED_DELAY: Ticks = Ticks(500_000);
/// Packets one try may read, for files whose timestamps never get to where they should.
const MAX_PACKETS: usize = 50_000;

/// Whether the format's own seek lands on the keyframe shown at or before a time.
fn finds_keyframes(format: &str) -> bool {
    format
        .split(',')
        .any(|name| matches!(name, "mp4" | "mov" | "matroska" | "webm"))
}

impl Demuxer {
    /// Repositions to the last keyframe of `stream` at or before `target` (a presentation time
    /// in its own timebase). In a damaged file, or when no keyframe comes before it, reading
    /// starts somewhere near instead.
    pub fn seek_stream(&mut self, stream: StreamIndex, target: Ticks) -> Result<(), MediaError> {
        let timebase = self.timebase(stream).unwrap_or(Timebase::MICROS);
        if finds_keyframes(&self.input().format_name()) || !self.is_selected(stream) {
            return self.input_mut().seek(Some(stream), target);
        }
        let start = self.input().start_time().unwrap_or(Ticks::ZERO);
        let start = start.rescale(Timebase::MICROS, timebase);
        let mut packet = Packet::new()?;
        let mut searched_from = Ticks(i64::MAX);
        for back in LOOK_BACK {
            let from = target - back.rescale(Timebase::MICROS, timebase);
            self.input_mut().seek(Some(stream), from)?;
            let found = self.last_keyframe(stream, target, searched_from, &mut packet);
            if let Some(decoded_at) = found {
                self.input_mut().seek(Some(stream), decoded_at)?;
                // Some formats (MPEG program streams) can land a little further on.
                let lands = self.starts_on_keyframe(stream, decoded_at, &mut packet);
                let to = if lands { decoded_at } else { from };
                return self.input_mut().seek(Some(stream), to);
            }
            if from <= start {
                return self.input_mut().seek(Some(stream), from);
            }
            searched_from = from;
        }
        let near = target - LOOK_BACK[0].rescale(Timebase::MICROS, timebase);
        self.input_mut().seek(Some(stream), near)
    }

    /// Whether the next packet of `stream` is the keyframe decoded at `decoded_at`.
    fn starts_on_keyframe(
        &mut self,
        stream: StreamIndex,
        decoded_at: Ticks,
        packet: &mut Packet,
    ) -> bool {
        for _ in 0..MAX_PACKETS {
            if !self.input_mut().read_packet(packet).unwrap_or(false) {
                return false;
            }
            if packet.stream_index() == stream {
                return packet.is_keyframe() && packet.dts().or(packet.pts()) == Some(decoded_at);
            }
        }
        false
    }

    /// Reads on for the last keyframe shown at or before `target` and decoded before `until`,
    /// and returns when it is decoded.
    fn last_keyframe(
        &mut self,
        stream: StreamIndex,
        target: Ticks,
        until: Ticks,
        packet: &mut Packet,
    ) -> Option<Ticks> {
        let timebase = self.timebase(stream).unwrap_or(Timebase::MICROS);
        let unstamped_delay = UNSTAMPED_DELAY.rescale(Timebase::MICROS, timebase);
        let mut found = None;
        for _ in 0..MAX_PACKETS {
            // An unreadable stretch ends the search; what was found before it still counts.
            if !self.input_mut().read_packet(packet).unwrap_or(false) {
                break;
            }
            if packet.stream_index() != stream {
                continue;
            }
            let Some(dts) = packet.dts().or(packet.pts()) else {
                continue;
            };
            if dts > target || dts > until {
                break;
            }
            let shown_by = packet.pts().unwrap_or(dts + unstamped_delay);
            if packet.is_keyframe() && shown_by <= target {
                found = Some(dts);
            }
        }
        found
    }
}

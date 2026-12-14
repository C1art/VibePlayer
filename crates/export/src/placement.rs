use cut::{CutPlan, StreamIndex, Ticks, Timebase};
use media::{Packet, Speed};

/// A kept piece and where it begins in the output.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement<'a> {
    pub plan: &'a CutPlan,
    /// In microseconds.
    pub offset: Ticks,
    /// How fast the piece plays in the output.
    pub speed: Speed,
}

impl Placement<'_> {
    /// A source timestamp stamped in `input`, moved onto the output timeline in `output`.
    pub fn place(&self, ticks: Ticks, input: Timebase, output: Timebase) -> Ticks {
        let rebased = self.plan.rebase(ticks, input);
        if self.speed == Speed::NORMAL {
            return rebased.rescale(input, output) + self.offset.rescale(Timebase::MICROS, output);
        }
        let wall = self
            .speed
            .media_to_wall(rebased.rescale(input, Timebase::MICROS));
        (wall + self.offset).rescale(Timebase::MICROS, output)
    }

    /// How long a stretch of the source lasts in the output.
    pub fn wall(&self, duration: Ticks) -> Ticks {
        self.speed.media_to_wall(duration)
    }

    pub fn restamp(
        &self,
        packet: &mut Packet,
        input: Timebase,
        output: Timebase,
        index: StreamIndex,
    ) {
        let pts = packet.pts().map(|pts| self.place(pts, input, output));
        let dts = packet.dts().map(|dts| self.place(dts, input, output));
        packet.set_timestamps(pts, dts);
        let duration = self.wall(packet.duration()).rescale(input, output);
        packet.set_duration(duration);
        packet.set_stream_index(index);
        packet.clear_position();
    }

    /// The piece's range in absolute microseconds.
    pub fn range(&self) -> (Ticks, Ticks) {
        self.plan.range_in(Timebase::MICROS)
    }

    /// Where a sample at `pts` (absolute microseconds) lands, counted in samples of `rate`.
    pub fn sample_at(&self, pts: Ticks, rate: i64) -> i64 {
        let samples = Timebase::new(1, rate).unwrap_or(Timebase::MICROS);
        (self.wall((pts - self.range().0).max(Ticks::ZERO)) + self.offset)
            .rescale(Timebase::MICROS, samples)
            .0
    }
}

/// Where re-encoded audio goes next: back to back with what came before, unless the output
/// has a real gap here (over 20 ms), which must stay or everything after it would play early.
pub(crate) fn next_audio_position(placed: i64, next: Option<i64>, rate: i64) -> i64 {
    let gap = rate / 50;
    match next {
        Some(next) if placed > next + gap => placed,
        Some(next) => next,
        None => placed,
    }
}

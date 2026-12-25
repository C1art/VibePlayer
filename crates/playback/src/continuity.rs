//! Keeping time moving evenly through files whose timestamps jump: recordings with parts cut
//! out, streams joined end to end, and packets with a damaged timestamp.

use std::collections::HashMap;

use cut::{StreamIndex, Ticks};

/// A step forward longer than this isn't a gap but a jump.
const LONGEST_GAP: Ticks = Ticks(10_000_000);
/// Timestamps going back more than this jump too; less is sloppy muxing.
const SLACK: Ticks = Ticks(1_000_000);

/// From `from` on (engine time, which never jumps), a file's own time is engine time less
/// `offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Jump {
    pub from: Ticks,
    pub offset: Ticks,
}

/// The file time at engine time `at`, given the jumps so far.
pub(crate) fn file_time(jumps: &[Jump], at: Ticks) -> Ticks {
    let jump = jumps.iter().rev().find(|jump| jump.from <= at);
    jump.map_or(at, |jump| at - jump.offset)
}

#[derive(Debug)]
struct Track {
    offset: Ticks,
    /// Engine time of the last packet, and how long after the one before it came.
    last: Ticks,
    step: Ticks,
    /// The file time of a packet that jumped, until the next one shows whether it meant it.
    jumped_to: Option<Ticks>,
}

/// Turns packets' file times into engine times. Starts over with every seek, when both agree.
#[derive(Debug, Default)]
pub(crate) struct Continuity {
    tracks: HashMap<StreamIndex, Track>,
    /// The offset of the latest jump.
    newest: Ticks,
}

impl Continuity {
    pub fn reset(&mut self) {
        self.tracks.clear();
        self.newest = Ticks::ZERO;
    }

    /// What to add to the times of a packet that says nothing about jumps itself, like a
    /// subtitle, which can come minutes after the one before.
    pub fn offset(&self) -> Ticks {
        self.newest
    }

    /// What to add to the times of a packet of `stream` decoded at `time` in the file, and the
    /// jump it starts, if it does.
    pub fn place(&mut self, stream: StreamIndex, time: Ticks) -> (Ticks, Option<Jump>) {
        let newest = self.newest;
        let others = self.tracks.iter().filter(|(other, _)| **other != stream);
        let others = others.map(|(_, track)| track.last).max();
        let track = self.tracks.entry(stream).or_insert(Track {
            offset: newest,
            last: time + newest,
            step: Ticks::ZERO,
            jumped_to: None,
        });
        let next = track.last + track.step;
        // Streams reach a jump one after the other; the later ones take the first one's offset
        // and so stay in step with it.
        let known = [track.offset, newest, Ticks::ZERO]
            .into_iter()
            .find(|&offset| {
                let placed = time + offset;
                // A stream that dropped out for a while comes back in step with the others.
                let in_step = others.is_some_and(|others| within(placed - others, SLACK));
                in_step && placed > next || within(placed - next, LONGEST_GAP)
            });
        let offset = match known {
            Some(offset) => offset,
            None => {
                let meant_it = track
                    .jumped_to
                    .replace(time)
                    .is_some_and(|before| within(time - before, SLACK));
                let carried_on = next - time;
                if !meant_it {
                    // Perhaps a damaged timestamp: this packet goes where it should have been.
                    track.last = next;
                    return (carried_on, None);
                }
                carried_on
            }
        };
        let placed = time + offset;
        if placed > track.last {
            track.step = (placed - track.last).min(SLACK);
        }
        track.last = placed;
        track.jumped_to = None;
        let leads = offset != track.offset && offset != newest;
        track.offset = offset;
        if !leads {
            return (offset, None);
        }
        self.newest = offset;
        let jump = Jump {
            from: placed,
            offset,
        };
        (offset, Some(jump))
    }
}

/// Whether `step` goes forward by no more than `most`, or back by no more than the slack.
fn within(step: Ticks, most: Ticks) -> bool {
    (Ticks::ZERO - SLACK..=most).contains(&step)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: StreamIndex = StreamIndex(0);
    const AUDIO: StreamIndex = StreamIndex(1);

    fn millis(ms: i64) -> Ticks {
        Ticks(ms * 1000)
    }

    /// Engine times, in milliseconds, of packets at the given file times.
    fn placed(continuity: &mut Continuity, stream: StreamIndex, times: &[i64]) -> Vec<i64> {
        let place = |&ms: &i64| (millis(ms) + continuity.place(stream, millis(ms)).0).0 / 1000;
        times.iter().map(place).collect()
    }

    #[test]
    fn a_single_damaged_timestamp_changes_nothing_else() {
        let mut continuity = Continuity::default();
        let times = [0, 40, 8_000_000, 120, 160];
        let engine = placed(&mut continuity, VIDEO, &times);
        assert_eq!(engine, [0, 40, 80, 120, 160]);
    }

    #[test]
    fn time_carries_on_when_a_joined_file_starts_over() {
        let mut continuity = Continuity::default();
        let engine = placed(&mut continuity, VIDEO, &[5000, 5040, 5080, 0, 40, 80, 120]);
        assert_eq!(engine, [5000, 5040, 5080, 5120, 5160, 5200, 5240]);
    }

    #[test]
    fn streams_that_jump_later_stay_in_step_with_the_first() {
        let mut continuity = Continuity::default();
        placed(&mut continuity, VIDEO, &[0, 40]);
        placed(&mut continuity, AUDIO, &[0, 20]);
        let video = placed(&mut continuity, VIDEO, &[900_000, 900_040, 900_080]);
        assert_eq!(video, [80, 120, 160]);
        // Still from before the jump, then after it.
        let audio = placed(&mut continuity, AUDIO, &[40, 60, 900_020, 900_040]);
        assert_eq!(audio, [40, 60, 100, 120]);
    }

    #[test]
    fn a_jump_maps_engine_time_back_to_the_files_own() {
        let mut continuity = Continuity::default();
        let jumps: Vec<Jump> = [0, 40, 900_000, 900_040, 900_080]
            .iter()
            .filter_map(|&ms| continuity.place(VIDEO, millis(ms)).1)
            .collect();
        assert_eq!(jumps.len(), 1);
        assert_eq!(file_time(&jumps, millis(40)), millis(40));
        assert_eq!(file_time(&jumps, millis(200)), millis(900_120));
    }

    #[test]
    fn a_stream_that_drops_out_comes_back_in_step() {
        let mut continuity = Continuity::default();
        placed(&mut continuity, AUDIO, &[0, 20]);
        let video: Vec<i64> = (0..500).map(|frame| frame * 40).collect();
        assert_eq!(placed(&mut continuity, VIDEO, &video), video);
        let audio = [20_000, 20_020, 20_040];
        assert_eq!(placed(&mut continuity, AUDIO, &audio), audio);
    }

    #[test]
    fn ordinary_gaps_are_left_alone() {
        let mut continuity = Continuity::default();
        let times = [0, 40, 9_000, 9_040];
        assert_eq!(placed(&mut continuity, VIDEO, &times), times);
    }
}

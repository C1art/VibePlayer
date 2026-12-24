//! Decoding toward one frame without decoding everything on the way.

use cut::{Ticks, Timebase};

/// Tells which packets on the way to a time matter, all times in microseconds.
///
/// A frame between a keyframe and the target is only needed as a reference for others, unless
/// it is the one shown at the target itself. It can't be that one once a packet was sent that
/// shows after it and not after the target.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Approach {
    target: Ticks,
    /// The latest time up to the target that a packet sent so far shows at.
    reached: Option<Ticks>,
}

impl Approach {
    pub fn new(target: Ticks) -> Approach {
        Approach {
            target,
            reached: None,
        }
    }

    /// Whether the packet showing at `pts`, sent next, matters only to frames that refer to it.
    pub fn passes(&mut self, pts: Option<Ticks>, timebase: Timebase) -> bool {
        let Some(pts) = pts.map(|pts| pts.rescale(timebase, Timebase::MICROS)) else {
            return false;
        };
        let passes = self.reached.is_some_and(|reached| pts < reached);
        if pts <= self.target {
            self.reached = self.reached.max(Some(pts));
        }
        passes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_frames_overtaken_before_the_target_are_passed_by() {
        // Decode order of a stream with two B-frames; the target falls on the frame at 5.
        let mut approach = Approach::new(Ticks(5));
        let passed: Vec<i64> = [0, 3, 1, 2, 6, 4, 5, 9, 7, 8]
            .into_iter()
            .filter(|&pts| approach.passes(Some(Ticks(pts)), Timebase::MICROS))
            .collect();
        assert_eq!(passed, [1, 2]);
    }

    #[test]
    fn a_long_frame_that_covers_the_target_is_kept() {
        // The B-frame at 1 stays on screen until 6, past the target.
        let mut approach = Approach::new(Ticks(5));
        for pts in [0, 6, 1] {
            assert!(!approach.passes(Some(Ticks(pts)), Timebase::MICROS));
        }
    }
}

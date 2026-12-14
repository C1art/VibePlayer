use std::fmt;

use crate::{StreamIndex, Ticks, Timebase};

/// The user's trim, in the primary stream's timebase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrimRequest {
    pub stream: StreamIndex,
    pub timebase: Timebase,
    pub start: Ticks,
    pub end: Ticks,
}

/// Where a cut actually lands. A lossless cut moves the start back to a keyframe, because
/// copied video can only begin on one; a smart cut keeps the start and re-encodes the frames up
/// to the next keyframe instead. The UI shows either before export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CutPlan {
    pub stream: StreamIndex,
    pub timebase: Timebase,
    pub requested_start: Ticks,
    pub start: Ticks,
    pub end: Ticks,
    /// Set for smart cuts: the head of the cut that is re-encoded.
    pub reencode: Option<ReencodedHead>,
}

/// The frames a smart cut re-encodes: decoded from `decode_from` (the keyframe before the
/// start), kept from the start up to `until` (the next keyframe, or the end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReencodedHead {
    pub decode_from: Ticks,
    pub until: Ticks,
    pub frames: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutError {
    /// The end is not after the start.
    EmptyRange,
    /// No keyframe at or before the start, so nothing can be copied from there.
    NoKeyframe,
}

impl fmt::Display for CutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CutError::EmptyRange => f.write_str("the end must be after the start"),
            CutError::NoKeyframe => f.write_str("no keyframe at or before the start"),
        }
    }
}

impl std::error::Error for CutError {}

impl TrimRequest {
    /// Plans the cut given the keyframe found at or before the start.
    pub fn plan(&self, keyframe: Option<Ticks>) -> Result<CutPlan, CutError> {
        if self.end <= self.start {
            return Err(CutError::EmptyRange);
        }
        let start = keyframe
            .filter(|&keyframe| keyframe <= self.start)
            .ok_or(CutError::NoKeyframe)?;
        Ok(CutPlan {
            stream: self.stream,
            timebase: self.timebase,
            requested_start: self.start,
            start,
            end: self.end,
            reencode: None,
        })
    }

    /// Plans a cut from the first keyframe, after the requested start, for when no keyframe
    /// comes before it (audio that starts before the first picture). Nothing before that
    /// keyframe can be decoded, so the start moves forward to it, and the plan says so.
    pub fn plan_from_first_keyframe(&self, first_keyframe: Ticks) -> Result<CutPlan, CutError> {
        if self.end <= first_keyframe.max(self.start) {
            return Err(CutError::EmptyRange);
        }
        Ok(CutPlan {
            stream: self.stream,
            timebase: self.timebase,
            requested_start: self.start,
            start: first_keyframe.max(self.start),
            end: self.end,
            reencode: None,
        })
    }

    /// Plans a frame-accurate cut that re-encodes from the start to `next_keyframe` (or the end,
    /// if that comes first). `frames` is how many frames that is. Falls back to a plain
    /// lossless plan when the start already is a keyframe.
    pub fn plan_smart(
        &self,
        keyframe_before: Option<Ticks>,
        next_keyframe: Option<Ticks>,
        frame_times: &[Ticks],
    ) -> Result<CutPlan, CutError> {
        if keyframe_before == Some(self.start) {
            return self.plan(keyframe_before);
        }
        let mut plan = self.plan(keyframe_before)?;
        let decode_from = plan.start;
        plan.start = self.start;
        let until = next_keyframe
            .filter(|&next| next > self.start && next < self.end)
            .unwrap_or(self.end);
        // Counted up to where re-encoding stops: the next keyframe, or the end if sooner.
        let frames = frame_times
            .iter()
            .filter(|&&time| time >= self.start && time < until)
            .count();
        plan.reencode = Some(ReencodedHead {
            decode_from,
            until,
            frames: u32::try_from(frames).unwrap_or(u32::MAX),
        });
        Ok(plan)
    }
}

impl CutPlan {
    /// How far the start moved back to reach a keyframe.
    pub fn start_shift(&self) -> Ticks {
        self.requested_start - self.start
    }

    pub fn duration(&self) -> Ticks {
        self.end - self.start
    }

    /// This plan's range expressed in another stream's timebase.
    pub fn range_in(&self, timebase: Timebase) -> (Ticks, Ticks) {
        (
            self.start.rescale(self.timebase, timebase),
            self.end.rescale(self.timebase, timebase),
        )
    }

    /// Whether a packet of the primary (video) stream belongs in the output. Frames shown
    /// before the start keyframe (open-GOP leading frames) can't be decoded without the
    /// previous GOP, so they go. Frames shown after the end are kept only if they're decoded
    /// before it, because frames inside the range may reference them.
    /// With a smart cut, only packets from the next keyframe on are copied.
    pub fn keeps_primary(&self, pts: Ticks, dts: Option<Ticks>) -> bool {
        let copy_from = self.copy_from();
        if pts < copy_from || copy_from >= self.end {
            return false;
        }
        pts < self.end || dts.is_some_and(|dts| dts < self.end)
    }

    /// Where decoding must begin: the keyframe the cut or its re-encoded head starts from.
    pub fn decode_from(&self) -> Ticks {
        self.reencode.map_or(self.start, |head| head.decode_from)
    }

    /// The plan when the whole video is re-encoded: it starts exactly where asked (or at the
    /// first picture, if asked before it), decoding from the keyframe before.
    pub fn exact(&self) -> CutPlan {
        let start = self.start.max(self.requested_start);
        CutPlan {
            start,
            reencode: (start != self.decode_from()).then_some(ReencodedHead {
                decode_from: self.decode_from(),
                until: self.end,
                frames: 0,
            }),
            ..*self
        }
    }

    /// Where byte-for-byte copying of the primary stream begins.
    pub fn copy_from(&self) -> Ticks {
        self.reencode.map_or(self.start, |head| head.until)
    }

    /// Whether a packet of any other stream, stamped in `timebase`, belongs in the output.
    pub fn keeps_other(&self, pts: Ticks, timebase: Timebase) -> bool {
        let (start, end) = self.range_in(timebase);
        pts >= start && pts < end
    }

    /// For a cue shown from `pts` for `duration` (in `timebase`) that starts before the cut:
    /// the part still on screen when the cut begins, as a new start and duration.
    pub fn on_screen_at_start(
        &self,
        pts: Ticks,
        duration: Ticks,
        timebase: Timebase,
    ) -> Option<(Ticks, Ticks)> {
        let (start, end) = self.range_in(timebase);
        let cue_end = pts + duration;
        (pts < start && cue_end > start).then(|| (start, cue_end.min(end) - start))
    }

    /// Moves a timestamp so the cut starts at zero.
    pub fn rebase(&self, ticks: Ticks, timebase: Timebase) -> Ticks {
        ticks - self.start.rescale(self.timebase, timebase)
    }

    /// Whether reading can stop: a packet decoded at `dts` in `timebase` is past every packet
    /// the output needs.
    pub fn is_past_end(&self, dts: Ticks, timebase: Timebase) -> bool {
        // B-frame reordering spans well under a second; give it two to be safe.
        let margin = Ticks(2_000).rescale(Timebase::MILLIS, timebase);
        dts > self.range_in(timebase).1 + margin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_before_the_first_keyframe_moves_forward_to_it() {
        let request = TrimRequest {
            stream: StreamIndex(0),
            timebase: Timebase::MILLIS,
            start: Ticks(-21),
            end: Ticks(3_000),
        };
        let plan = request.plan_from_first_keyframe(Ticks(0)).unwrap();
        assert_eq!(plan.start, Ticks(0));
        assert_eq!(plan.start_shift(), Ticks(-21));
        assert_eq!(
            request.plan_from_first_keyframe(Ticks(3_000)),
            Err(CutError::EmptyRange)
        );
    }

    #[test]
    fn an_exact_plan_starts_where_asked_and_decodes_from_the_keyframe() {
        let request = TrimRequest {
            stream: StreamIndex(0),
            timebase: Timebase::MILLIS,
            start: Ticks(1_520),
            end: Ticks(3_000),
        };
        let exact = request.plan(Some(Ticks(1_000))).unwrap().exact();
        assert_eq!(exact.start, Ticks(1_520));
        assert_eq!(exact.decode_from(), Ticks(1_000));
        let on_keyframe = TrimRequest {
            start: Ticks(1_000),
            ..request
        };
        assert_eq!(
            on_keyframe
                .plan(Some(Ticks(1_000)))
                .unwrap()
                .exact()
                .reencode,
            None
        );
    }

    #[test]
    fn a_cue_still_showing_at_the_start_is_shortened_to_begin_there() {
        let plan = CutPlan {
            stream: StreamIndex(0),
            timebase: Timebase::MILLIS,
            requested_start: Ticks(5_000),
            start: Ticks(5_000),
            end: Ticks(9_000),
            reencode: None,
        };
        let cue =
            |pts, duration| plan.on_screen_at_start(Ticks(pts), Ticks(duration), Timebase::MILLIS);
        assert_eq!(cue(4_800, 2_200), Some((Ticks(5_000), Ticks(2_000))));
        assert_eq!(cue(4_000, 9_000), Some((Ticks(5_000), Ticks(4_000))));
        assert_eq!(cue(4_000, 500), None);
        assert_eq!(cue(5_000, 500), None);
    }

    fn ms() -> Timebase {
        Timebase::MILLIS
    }

    fn request(start: i64, end: i64) -> TrimRequest {
        TrimRequest {
            stream: StreamIndex(0),
            timebase: ms(),
            start: Ticks(start),
            end: Ticks(end),
        }
    }

    #[test]
    fn start_snaps_back_to_the_keyframe() {
        let plan = request(5_300, 9_000).plan(Some(Ticks(5_000))).unwrap();
        assert_eq!(plan.start, Ticks(5_000));
        assert_eq!(plan.start_shift(), Ticks(300));
        assert_eq!(plan.duration(), Ticks(4_000));
    }

    #[test]
    fn start_on_a_keyframe_does_not_move() {
        let plan = request(5_000, 9_000).plan(Some(Ticks(5_000))).unwrap();
        assert_eq!(plan.start_shift(), Ticks::ZERO);
    }

    #[test]
    fn empty_or_reversed_ranges_are_rejected() {
        assert_eq!(
            request(5_000, 5_000).plan(Some(Ticks(0))),
            Err(CutError::EmptyRange)
        );
        assert_eq!(
            request(6_000, 5_000).plan(Some(Ticks(0))),
            Err(CutError::EmptyRange)
        );
    }

    #[test]
    fn a_keyframe_after_the_start_cannot_be_used() {
        assert_eq!(
            request(100, 900).plan(Some(Ticks(200))),
            Err(CutError::NoKeyframe)
        );
        assert_eq!(request(100, 900).plan(None), Err(CutError::NoKeyframe));
    }

    #[test]
    fn open_gop_leading_frames_before_the_keyframe_are_dropped() {
        let plan = request(5_000, 9_000).plan(Some(Ticks(5_000))).unwrap();
        assert!(!plan.keeps_primary(Ticks(4_960), Some(Ticks(5_000))));
        assert!(plan.keeps_primary(Ticks(5_000), Some(Ticks(4_920))));
    }

    #[test]
    fn reference_frames_decoded_before_the_end_are_kept() {
        let plan = request(0, 9_000).plan(Some(Ticks(0))).unwrap();
        assert!(plan.keeps_primary(Ticks(9_080), Some(Ticks(8_960))));
        assert!(!plan.keeps_primary(Ticks(9_080), Some(Ticks(9_000))));
    }

    #[test]
    fn other_streams_are_cut_in_their_own_timebase() {
        let plan = request(5_000, 9_000).plan(Some(Ticks(5_000))).unwrap();
        let audio = Timebase::new(1, 48_000).unwrap();
        assert!(!plan.keeps_other(Ticks(239_999), audio));
        assert!(plan.keeps_other(Ticks(240_000), audio));
        assert!(!plan.keeps_other(Ticks(432_000), audio));
    }

    #[test]
    fn rebasing_puts_the_start_at_zero_in_any_timebase() {
        let plan = request(5_300, 9_000).plan(Some(Ticks(5_000))).unwrap();
        let audio = Timebase::new(1, 48_000).unwrap();
        assert_eq!(plan.rebase(Ticks(240_000), audio), Ticks::ZERO);
        assert_eq!(plan.rebase(Ticks(5_040), ms()), Ticks(40));
    }

    /// One frame every 40 ms from `from` up to (not including) `to`.
    fn frames(from: i64, to: i64) -> Vec<Ticks> {
        (from..to).step_by(40).map(Ticks).collect()
    }

    #[test]
    fn smart_cuts_keep_the_start_and_copy_from_the_next_keyframe() {
        let plan = request(5_300, 9_000)
            .plan_smart(
                Some(Ticks(5_000)),
                Some(Ticks(6_000)),
                &frames(5_300, 6_000),
            )
            .unwrap();
        assert_eq!(plan.start, Ticks(5_300));
        assert_eq!(plan.start_shift(), Ticks::ZERO);
        let head = plan.reencode.unwrap();
        assert_eq!(
            (head.decode_from, head.until, head.frames),
            (Ticks(5_000), Ticks(6_000), 18)
        );
        assert!(!plan.keeps_primary(Ticks(5_960), Some(Ticks(5_920))));
        assert!(plan.keeps_primary(Ticks(6_000), Some(Ticks(5_920))));
        assert_eq!(plan.rebase(Ticks(6_000), ms()), Ticks(700));
    }

    #[test]
    fn smart_cuts_starting_on_a_keyframe_stay_lossless() {
        let plan = request(5_000, 9_000)
            .plan_smart(Some(Ticks(5_000)), Some(Ticks(6_000)), &[])
            .unwrap();
        assert_eq!(plan.reencode, None);
    }

    #[test]
    fn a_smart_cut_inside_one_gop_re_encodes_everything_and_copies_nothing() {
        let plan = request(5_300, 5_800)
            .plan_smart(
                Some(Ticks(5_000)),
                Some(Ticks(6_000)),
                &frames(5_300, 6_000),
            )
            .unwrap();
        let head = plan.reencode.unwrap();
        assert_eq!(head.until, Ticks(5_800));
        // Counted up to the end, not the next keyframe: 5.30, 5.34, ... 5.78.
        assert_eq!(head.frames, 13);
        assert!(!plan.keeps_primary(Ticks(6_000), Some(Ticks(5_700))));
    }

    #[test]
    fn reading_stops_two_seconds_past_the_end() {
        let plan = request(0, 9_000).plan(Some(Ticks(0))).unwrap();
        assert!(!plan.is_past_end(Ticks(11_000), ms()));
        assert!(plan.is_past_end(Ticks(11_001), ms()));
    }
}

//! Chapters for the output: those overlapping each kept piece, clipped to it and moved to where
//! the piece lands.

use cut::{CutPlan, Ticks, Timebase};
use media::{Chapter, Speed};

/// `pieces` are the kept pieces in order, each with the speed it plays at.
pub(crate) fn chapters(chapters: &[Chapter], pieces: &[(&CutPlan, Speed)]) -> Vec<Chapter> {
    let mut joined: Vec<Chapter> = Vec::new();
    let mut offset = Ticks::ZERO;
    for &(plan, speed) in pieces {
        for chapter in chapters {
            let (start, end) = plan.range_in(chapter.timebase);
            if chapter.end <= start || chapter.start >= end {
                continue;
            }
            let shift = offset.rescale(Timebase::MICROS, chapter.timebase);
            let placed = Chapter {
                timebase: chapter.timebase,
                start: speed.media_to_wall(chapter.start.max(start) - start) + shift,
                end: speed.media_to_wall(chapter.end.min(end) - start) + shift,
                metadata: chapter.metadata.clone(),
            };
            // A chapter running across a join stays one chapter.
            match joined.last_mut() {
                Some(last) if last.metadata == placed.metadata && last.end >= placed.start => {
                    last.end = placed.end;
                }
                _ => joined.push(placed),
            }
        }
        offset =
            offset + speed.media_to_wall(plan.duration().rescale(plan.timebase, Timebase::MICROS));
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;
    use cut::StreamIndex;

    fn piece(start: i64, end: i64) -> CutPlan {
        CutPlan {
            stream: StreamIndex(0),
            timebase: Timebase::MILLIS,
            requested_start: Ticks(start),
            start: Ticks(start),
            end: Ticks(end),
            reencode: None,
        }
    }

    fn chapter(start: i64, end: i64, title: &str) -> Chapter {
        Chapter {
            timebase: Timebase::MILLIS,
            start: Ticks(start),
            end: Ticks(end),
            metadata: vec![("title".into(), title.into())],
        }
    }

    #[test]
    fn chapters_follow_their_pieces_and_stay_whole_across_a_join() {
        let source = [chapter(0, 4_000, "one"), chapter(4_000, 10_000, "two")];
        let pieces = [
            piece(1_000, 3_000),
            piece(3_500, 5_000),
            piece(8_000, 9_000),
        ];
        let timed: Vec<(&CutPlan, Speed)> =
            pieces.iter().map(|plan| (plan, Speed::NORMAL)).collect();
        let placed: Vec<(i64, i64, String)> = chapters(&source, &timed)
            .into_iter()
            .map(|c| (c.start.0, c.end.0, c.metadata[0].1.clone()))
            .collect();
        assert_eq!(
            placed,
            [
                (0, 2_500, "one".to_owned()),
                (2_500, 4_500, "two".to_owned()),
            ]
        );
    }
}

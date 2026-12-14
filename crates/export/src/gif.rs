//! The palette a GIF export is drawn with, from frames spread over its pieces.

use std::path::Path;

use cut::{Crop, Ticks, Timebase};
use media::{Demuxer, RgbaImage, Rotation, ThumbnailExtractor, gif_palette};

use crate::ExportError;
use crate::job::Segment;

/// Enough frames to see every scene's colors without decoding the whole clip twice.
const SAMPLES: usize = 24;
/// Samples are small: only their colors count.
const SAMPLE_WIDTH: u32 = 320;

/// The palette for `segments` of the video, turned by `turn` and cropped as each segment is.
pub(crate) fn palette(
    source: &Path,
    demuxer: &Demuxer,
    segments: &[Segment],
    turn: Rotation,
) -> Result<RgbaImage, ExportError> {
    let stream = segments
        .first()
        .map(|segment| segment.plan.stream)
        .ok_or(cut::CutError::EmptyRange)?;
    let view_params = demuxer.stream_params(stream)?;
    let view = view_params.view();
    let rotation = view.rotation().then(turn);
    let upright = if rotation.is_sideways() {
        (view.height(), view.width())
    } else {
        (view.width(), view.height())
    };
    let origin = demuxer.info().start_time;
    let mut extractor = ThumbnailExtractor::open(source, SAMPLE_WIDTH)?;
    let mut samples = Vec::with_capacity(SAMPLES);
    for (at, crop) in sample_times(segments, SAMPLES) {
        let Some(image) = extractor.extract(at - origin)? else {
            continue;
        };
        let image = image.turned(turn);
        samples.push(match crop {
            Some(crop) => image.cropped(crop.scaled(upright, (image.width, image.height))),
            None => image,
        });
    }
    if samples.is_empty() {
        return Err(media::MediaError::Unsupported("no frames to draw a GIF from".into()).into());
    }
    Ok(gif_palette(&samples)?)
}

/// `count` times (absolute microseconds) spread evenly over the segments, each with its crop.
fn sample_times(segments: &[Segment], count: usize) -> Vec<(Ticks, Option<Crop>)> {
    let ranges: Vec<(Ticks, Ticks, Option<Crop>)> = segments
        .iter()
        .map(|segment| {
            let (start, end) = segment.plan.range_in(Timebase::MICROS);
            (start, end, segment.crop)
        })
        .collect();
    let total: i64 = ranges
        .iter()
        .map(|(start, end, _)| (end.0 - start.0).max(0))
        .sum();
    if total == 0 {
        return Vec::new();
    }
    (0..count)
        .filter_map(|index| {
            // The middle of each of `count` equal slices of the kept time.
            let mut left = (2 * index as i64 + 1) * total / (2 * count as i64);
            ranges.iter().find_map(|(start, end, crop)| {
                let length = (end.0 - start.0).max(0);
                if left < length {
                    Some((Ticks(start.0 + left), *crop))
                } else {
                    left -= length;
                    None
                }
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use cut::{CutPlan, StreamIndex};

    use super::*;

    fn segment(start: i64, end: i64) -> Segment {
        Segment::plain(CutPlan {
            stream: StreamIndex(0),
            timebase: Timebase::MICROS,
            requested_start: Ticks(start),
            start: Ticks(start),
            end: Ticks(end),
            reencode: None,
        })
    }

    #[test]
    fn samples_spread_evenly_over_the_kept_time_only() {
        // 10 s kept from 0 and 10 s from 100 s: four samples land 2.5 s apart.
        let times = sample_times(
            &[segment(0, 10_000_000), segment(100_000_000, 110_000_000)],
            4,
        );
        let seconds: Vec<i64> = times.iter().map(|(at, _)| at.0 / 100_000).collect();
        assert_eq!(seconds, vec![25, 75, 1025, 1075]);
    }
}

//! Which streams an export keeps and how its re-encoded picture is sized, from its options.

use std::path::Path;

use cut::{StreamIndex, Ticks, Timebase};
use media::{AudioEdits, Demuxer, GifStyle, MaxSize, StreamInfo, StreamKind};

use crate::ExportError;
use crate::job::{MetadataKeep, OutputKind, OutputOptions, Segment, SizeLimit, SubtitleKeep};
use crate::merge::MergedAudio;
use crate::remux::{DEFAULT_AUDIO_BIT_RATE, Output, is_attached_picture};
use crate::sizing::video_bit_rate_for;

/// Whether the options keep `stream` in the output at all.
pub(crate) fn wanted(
    stream: &StreamInfo,
    cut_on: StreamIndex,
    audio: &AudioEdits,
    options: &OutputOptions,
) -> bool {
    match stream.kind {
        _ if matches!(options.kind, OutputKind::Gif { .. }) => stream.index == cut_on,
        StreamKind::Video => options.kind != OutputKind::AudioOnly || is_attached_picture(stream),
        StreamKind::Audio => !audio.get(stream.index).is_removed(),
        StreamKind::Subtitle => {
            options.subtitles == SubtitleKeep::Keep && options.kind != OutputKind::AudioOnly
        }
        StreamKind::Other => options.metadata == MetadataKeep::Keep,
    }
}

/// Every output stream, the merged track once.
pub(crate) fn output_indexes(
    outputs: &[Option<Output>],
    merged: Option<&MergedAudio>,
) -> Vec<StreamIndex> {
    let mut indexes: Vec<StreamIndex> = outputs
        .iter()
        .flatten()
        .filter_map(|output| match output {
            Output::Copy { index, .. } | Output::Picture { index, .. } => Some(*index),
            Output::Encode(reencode) => Some(reencode.index),
            Output::Transcode(transcode) => Some(transcode.index),
            Output::Merged { .. } => None,
        })
        .collect();
    indexes.extend(merged.map(|mix| mix.index));
    indexes
}

pub(crate) fn max_size(options: &OutputOptions) -> Option<MaxSize> {
    match (options.kind, options.size) {
        (OutputKind::Gif { long_side, .. }, _) => Some(MaxSize::LongSide(long_side)),
        (_, SizeLimit::ShortSide(lines)) => Some(MaxSize::ShortSide(lines)),
        _ => None,
    }
}

/// The video bit rate that makes each file about the size asked for, if one was.
pub(crate) fn target_bit_rate(
    info: &media::MediaInfo,
    audio: &AudioEdits,
    options: &OutputOptions,
    segments: &[Segment],
) -> Option<u64> {
    let SizeLimit::FileSize(bytes) = options.size else {
        return None;
    };
    if matches!(options.kind, OutputKind::Gif { .. }) {
        return None;
    }
    let duration = segments.iter().fold(Ticks::ZERO, |total, segment| {
        let length = segment
            .plan
            .duration()
            .rescale(segment.plan.timebase, Timebase::MICROS);
        total + segment.speed.media_to_wall(length)
    });
    let audio_bit_rate: u64 = info
        .streams_of(StreamKind::Audio)
        .filter(|stream| !audio.get(stream.index).is_removed())
        .map(|stream| stream.bit_rate.unwrap_or(DEFAULT_AUDIO_BIT_RATE))
        .sum();
    Some(video_bit_rate_for(bytes, duration, audio_bit_rate))
}

pub(crate) fn gif_style(
    source: &Path,
    demuxer: &Demuxer,
    segments: &[Segment],
    options: &OutputOptions,
) -> Result<Option<GifStyle>, ExportError> {
    let OutputKind::Gif { frame_rate, .. } = options.kind else {
        return Ok(None);
    };
    Ok(Some(GifStyle {
        frame_rate,
        palette: crate::gif::palette(source, demuxer, segments, options.turn)?,
    }))
}

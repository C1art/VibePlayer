//! Which streams an export keeps and how its re-encoded picture is sized, from its options.

use std::path::Path;

use cut::{StreamIndex, Ticks, Timebase};
use media::{AudioEdits, Demuxer, GifStyle, MaxSize, StreamDetails, StreamInfo, StreamKind};

use crate::ExportError;
use crate::job::{MetadataKeep, OutputKind, OutputOptions, Segment, SizeLimit, SubtitleKeep};
use crate::merge::MergedAudio;
use crate::remux::{DEFAULT_AUDIO_BIT_RATE, Output, is_attached_picture};
use crate::sizing::{measured_bit_rate, video_bit_rate_for};

/// Whether the options keep `stream` in the output at all.
pub(crate) fn wanted(
    stream: &StreamInfo,
    cut_on: StreamIndex,
    audio: &AudioEdits,
    options: &OutputOptions,
) -> bool {
    match stream.kind {
        // No format can be told about a codec FFmpeg doesn't know, such as the spatial audio
        // some phones record next to the ordinary track.
        StreamKind::Video | StreamKind::Audio if stream.codec == "none" => false,
        // A cover too damaged to read; no format takes a picture without a size.
        StreamKind::Video if stream.index != cut_on && has_no_size(stream) => false,
        _ if matches!(options.kind, OutputKind::Gif { .. }) => stream.index == cut_on,
        StreamKind::Video => options.kind != OutputKind::AudioOnly || is_attached_picture(stream),
        StreamKind::Audio => !audio.get(stream.index).is_removed(),
        StreamKind::Subtitle => {
            options.subtitles == SubtitleKeep::Keep && options.kind != OutputKind::AudioOnly
        }
        StreamKind::Other => options.metadata == MetadataKeep::Keep,
    }
}

fn has_no_size(stream: &StreamInfo) -> bool {
    matches!(&stream.details, StreamDetails::Video(video) if video.width == 0)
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

/// The video bit rate that makes each file about the size asked for, if one was. Audio takes
/// its share first: `reencoded` says which tracks aren't copied.
pub(crate) fn target_bit_rate(
    source: &Path,
    info: &media::MediaInfo,
    audio: &AudioEdits,
    options: &OutputOptions,
    segments: &[Segment],
    reencoded: impl Fn(&StreamInfo) -> bool,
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
    let merges = !MergedAudio::inputs(info, audio).is_empty();
    let bit_rate = |stream: &StreamInfo| {
        if (merges || reencoded(stream)) && !is_lossless(&stream.codec) {
            return options.audio_bit_rate(stream.bit_rate);
        }
        // Matroska doesn't say; a guess could miss the size by the whole audio track.
        stream
            .bit_rate
            .or_else(|| measured_bit_rate(source, stream.index, &segments.first()?.plan))
            .unwrap_or(DEFAULT_AUDIO_BIT_RATE)
    };
    let kept = info
        .streams_of(StreamKind::Audio)
        .filter(|stream| !audio.get(stream.index).is_removed())
        .map(bit_rate);
    let audio_bit_rate = if merges {
        kept.max().unwrap_or(0)
    } else {
        kept.sum()
    };
    Some(video_bit_rate_for(bytes, duration, audio_bit_rate))
}

/// Whether re-encoding in the same codec takes about as much room as the source did.
fn is_lossless(codec: &str) -> bool {
    codec.starts_with("pcm_") || matches!(codec, "flac" | "alac" | "wavpack" | "tta")
}

/// How to draw a GIF, whether asked for or because the source is one that has to be re-encoded.
pub(crate) fn gif_style(
    source: &Path,
    demuxer: &Demuxer,
    segments: &[Segment],
    options: &OutputOptions,
    extension: &str,
) -> Result<Option<GifStyle>, ExportError> {
    let frame_rate = match options.kind {
        OutputKind::Gif { frame_rate, .. } => Some(frame_rate),
        _ if extension.eq_ignore_ascii_case("gif") => None,
        _ => return Ok(None),
    };
    Ok(Some(GifStyle {
        frame_rate,
        palette: crate::gif::palette(source, demuxer, segments, options.turn)?,
    }))
}

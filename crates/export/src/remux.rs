//! Writes the kept pieces of the source, back to back, into one file: streams copied where
//! they can be, audio re-encoded where edits or joins need it.

use std::cell::Cell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use cut::{CutError, CutPlan, StreamIndex, Ticks, Timebase};
use media::{Decibels, Demuxer, Muxer, Rotation, Speed, StreamDetails, StreamInfo, StreamKind};

use crate::ExportError;
use crate::choices::{gif_style, max_size, output_indexes, target_bit_rate, wanted};
use crate::job::{ExportRequest, LoudnessChange, MetadataKeep, OutputKind, Segment};
use crate::lead_in::SubtitleOutput;
use crate::loudness::normalizing_gain;
use crate::merge::MergedAudio;
use crate::piece::{PrimaryTrack, Writer};
use crate::placement::Placement;
use crate::reencode::{AudioCodec, Reencode};
use crate::timeline;
use crate::transcode::{Look, VideoReencode};

pub(crate) const DEFAULT_AUDIO_BIT_RATE: u64 = 192_000;

pub(crate) enum Output {
    Copy {
        index: StreamIndex,
        input_timebase: Timebase,
        output_timebase: Timebase,
    },
    Encode(Box<Reencode>),
    /// The cut-on video, decoded and encoded again for crop or speed.
    Transcode(Box<VideoReencode>),
    /// One of the audio tracks mixed into the merged track.
    Merged {
        slot: usize,
        input_timebase: Timebase,
    },
    /// Cover art: one packet with no place on the timeline, kept whatever the cut.
    Picture {
        index: StreamIndex,
        written: bool,
    },
}

pub(crate) struct Remuxed {
    pub reencoded_frames: usize,
    /// The streams set up in the file, and how many of them got any packets: a track with
    /// nothing in the cut (no cue, or audio that starts later) may be left out by the format.
    pub streams: usize,
    pub streams_with_packets: usize,
    pub reencoded_audio: bool,
    /// The cut-on stream in the output, when it is video.
    pub video: Option<StreamIndex>,
    /// Of everything written, in microseconds.
    pub duration: Ticks,
    pub video_encoder: Option<&'static str>,
    pub left_out_subtitles: usize,
}

/// Writes `segments` (one for a plain trim) in order. Joined segments have their audio
/// re-encoded, because audio frames don't line up at the joins.
pub(crate) fn remux(
    request: &ExportRequest,
    temp: &Path,
    segments: &[Segment],
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Remuxed, ExportError> {
    let (source, audio, options) = (&request.source, &request.audio, &request.options);
    let first = &segments.first().ok_or(CutError::EmptyRange)?.plan;
    let joined = segments.len() > 1;
    let speed_changed = segments
        .iter()
        .any(|segment| segment.speed != Speed::NORMAL);
    let slowest = segments
        .iter()
        .map(|segment| segment.speed)
        .min()
        .unwrap_or(Speed::NORMAL);
    let demuxer = Demuxer::open(source)?;
    let info = demuxer.info();
    let cut_on_video = info
        .stream(first.stream)
        .is_some_and(|stream| stream.kind == StreamKind::Video && !is_attached_picture(stream));
    let transcoded = cut_on_video
        && (segments.iter().any(Segment::reencodes_video) || options.reencodes_video());
    let audio_shift = if cut_on_video {
        options.audio_shift
    } else {
        Ticks::ZERO
    };
    // A re-encode can start on any frame, so every piece starts exactly where asked.
    let pieces: Vec<CutPlan> = segments
        .iter()
        .map(|segment| {
            if transcoded {
                segment.plan.exact()
            } else {
                segment.plan
            }
        })
        .collect();
    let extension = temp
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    let mut muxer = Muxer::create(temp)?;
    let mut outputs: Vec<Option<Output>> = Vec::new();
    let mut reencoded_audio = false;
    let mut left_out_subtitles = 0;
    let merged_inputs = MergedAudio::inputs(&info, audio);
    let mut merged: Option<MergedAudio> = None;
    // Measuring reads as much of the source as a copy does; next to a video re-encode it is quick.
    let measuring = match options.loudness {
        LoudnessChange::Normalize if transcoded => 0.1,
        LoudnessChange::Normalize => 0.5,
        _ => 0.0,
    };
    let tracks = (info.streams_of(StreamKind::Audio))
        .filter(|stream| wanted(stream, first.stream, audio, options))
        .count();
    let measured = Cell::new(0);
    let gain = |stream: StreamIndex| -> Result<Decibels, ExportError> {
        if options.loudness != LoudnessChange::Normalize {
            return Ok(Decibels(0));
        }
        let before = measured.replace(measured.get() + 1) as f32;
        normalizing_gain(source, stream, segments, cancel, &|fraction| {
            progress(measuring * (before + fraction) / tracks.max(1) as f32);
        })
    };
    let reencodes = |stream: &StreamInfo| {
        joined
            || speed_changed
            || options.reencodes_audio()
            || options.converts_audio(&stream.codec)
            || segments
                .iter()
                .any(|segment| segment.changes_level(stream.index))
            || rewritten_losslessly(&info, stream)
    };
    for stream in &info.streams {
        let Some(input_timebase) = stream.timebase else {
            outputs.push(None);
            continue;
        };
        let output = if !wanted(stream, first.stream, audio, options) {
            None
        } else if transcoded && stream.index == first.stream {
            let look = Look {
                crop: segments[0].crop,
                turn: options.turn,
                max_size: max_size(options),
                quality: request.quality,
                bit_rate: target_bit_rate(source, &info, audio, options, segments, reencodes),
                gif: gif_style(source, &demuxer, segments, options, extension)?,
            };
            let reencode = VideoReencode::open(
                &demuxer,
                &mut muxer,
                stream.index,
                extension,
                video_frame_rate(stream),
                slowest,
                look,
            )?;
            Some(Output::Transcode(Box::new(reencode)))
        } else if speed_changed && stream.kind == StreamKind::Video && !is_attached_picture(stream)
        {
            // Another video track would play at the wrong speed.
            None
        } else if merged_inputs.contains(&stream.index) {
            reencoded_audio = true;
            // The merged track takes the place of the first of the tracks it mixes.
            let mix = match &mut merged {
                Some(mix) => mix,
                None => {
                    let mut mix = MergedAudio::new(
                        &demuxer,
                        &mut muxer,
                        &info,
                        merged_inputs.clone(),
                        options,
                    )?;
                    mix.gains = merged_inputs
                        .iter()
                        .map(|input| gain(*input))
                        .collect::<Result<_, _>>()?;
                    merged.insert(mix)
                }
            };
            mix.slot(stream.index).map(|slot| Output::Merged {
                slot,
                input_timebase,
            })
        } else if stream.kind == StreamKind::Audio && reencodes(stream) {
            reencoded_audio = true;
            let mut reencode = Reencode::open(
                &demuxer,
                &mut muxer,
                stream.index,
                input_timebase,
                AudioCodec {
                    name: options.audio_encoder(stream),
                    bit_rate: options.audio_bit_rate(stream.bit_rate),
                },
                joined,
            )?;
            reencode.gain = gain(stream.index)?;
            Some(Output::Encode(Box::new(reencode)))
        } else if !muxer.can_hold(&demuxer, stream.index)
            && (stream.kind != StreamKind::Audio && stream.index != first.stream)
        {
            // Tracks the format has no place for (e.g. image subtitles in MP4) stay behind.
            left_out_subtitles += usize::from(stream.kind == StreamKind::Subtitle);
            None
        } else {
            match muxer.add_copied_stream(&demuxer, stream.index) {
                Ok(index) if is_attached_picture(stream) => Some(Output::Picture {
                    index,
                    written: false,
                }),
                Ok(index) => {
                    if stream.kind == StreamKind::Video && options.turn != Rotation::None {
                        let own = demuxer.stream_params(stream.index)?.view().rotation();
                        muxer.set_rotation(index, own.then(options.turn))?;
                    }
                    Some(Output::Copy {
                        index,
                        input_timebase,
                        output_timebase: input_timebase,
                    })
                }
                // Data streams some containers can't carry aren't worth failing the export.
                Err(_) if stream.kind == StreamKind::Other => None,
                Err(error) => return Err(error.into()),
            }
        };
        outputs.push(output);
    }
    let gif = matches!(options.kind, OutputKind::Gif { .. });
    if options.metadata == MetadataKeep::Strip {
        for index in output_indexes(&outputs, merged.as_ref()) {
            muxer.keep_only_language(index)?;
        }
    } else if !gif {
        muxer.copy_metadata(&demuxer);
    }
    if !gif {
        let timed: Vec<(&CutPlan, Speed)> = pieces
            .iter()
            .zip(segments)
            .map(|(plan, segment)| (plan, segment.speed))
            .collect();
        muxer.set_chapters(&timeline::chapters(&info.chapters, &timed))?;
    }
    muxer.write_header().map_err(|error| match error {
        media::MediaError::Unsupported(_) if extension != "mkv" => ExportError::Container {
            format: extension.to_owned(),
            tracks: describe_tracks(&info, &outputs),
        },
        other => other.into(),
    })?;
    for output in outputs.iter_mut().flatten() {
        match output {
            Output::Copy {
                index,
                output_timebase,
                ..
            } => *output_timebase = muxer.timebase(*index).unwrap_or(*output_timebase),
            Output::Picture { .. } | Output::Merged { .. } => {}
            Output::Encode(reencode) => {
                reencode.output_timebase = muxer
                    .timebase(reencode.index)
                    .unwrap_or(reencode.output_timebase);
            }
            Output::Transcode(transcode) => {
                transcode.output_timebase = muxer
                    .timebase(transcode.index)
                    .unwrap_or(transcode.output_timebase);
            }
        }
    }
    if let Some(mix) = &mut merged {
        mix.output_timebase = muxer.timebase(mix.index).unwrap_or(mix.output_timebase);
    }
    let mapped: Vec<StreamIndex> = outputs
        .iter()
        .enumerate()
        .filter(|(_, output)| output.is_some())
        .map(|(index, _)| StreamIndex(index))
        .collect();
    // The merged tracks become one.
    let streams = mapped.len() + 1 - merged_inputs.len().max(1);
    let primary = match outputs.get(first.stream.0) {
        Some(Some(Output::Copy {
            index,
            input_timebase,
            output_timebase,
        })) => Some(PrimaryTrack::new(
            *index,
            *input_timebase,
            *output_timebase,
            frame_duration(&info, first.stream),
        )),
        _ => None,
    };
    let transcode = match outputs.get(first.stream.0) {
        Some(Some(Output::Transcode(transcode))) => {
            Some((transcode.index, transcode.encoder_name()))
        }
        _ => None,
    };
    let video = info
        .streams
        .get(first.stream.0)
        .filter(|stream| stream.kind == StreamKind::Video)
        .and(primary.as_ref().map(|track| track.index))
        .or(transcode.map(|(index, _)| index));
    let subtitles = subtitle_outputs(&info.streams, &outputs);
    let mut writer = Writer::new(
        source, demuxer, muxer, outputs, merged, subtitles, primary, cancel,
    );
    writer.select_streams(&mapped);
    writer.set_audio_shift(audio_shift, first.stream);

    let durations: Vec<Ticks> = pieces
        .iter()
        .map(|plan| plan.duration().rescale(plan.timebase, Timebase::MICROS))
        .collect();
    let total = durations.iter().map(|d| d.0).sum::<i64>().max(1) as f64;
    let mut offset = Ticks::ZERO;
    let mut done = Ticks::ZERO;
    for (number, ((plan, duration), segment)) in
        pieces.iter().zip(&durations).zip(segments).enumerate()
    {
        let piece = Placement {
            plan,
            offset,
            speed: segment.speed,
            crop: segment.crop,
            levels: &segment.levels,
        };
        let report = |fraction: f32| {
            let written = (done.0 as f64 + f64::from(fraction) * duration.0 as f64) / total;
            progress(measuring + (1.0 - measuring) * written as f32);
        };
        writer.write_piece(&piece, number + 1 < pieces.len(), &report)?;
        done = done + *duration;
        offset = writer.next_offset(offset + piece.wall(*duration));
    }
    let reencoded_frames = writer.reencoded_frames();
    let muxer = writer.finish()?;
    let streams_with_packets = muxer.streams_with_packets();
    if streams_with_packets == 0 {
        return Err(ExportError::Empty);
    }
    // Stopping here keeps a cancel from being outlasted by the trailer and verification.
    if cancel.load(Ordering::Relaxed) {
        return Err(ExportError::Cancelled);
    }
    muxer.finish()?;
    progress(1.0);
    Ok(Remuxed {
        reencoded_frames,
        streams,
        streams_with_packets,
        reencoded_audio,
        video,
        duration: offset,
        video_encoder: transcode.map(|(_, name)| name),
        left_out_subtitles,
    })
}

/// What the output holds, e.g. `VP9 video and OPUS audio`.
fn describe_tracks(info: &media::MediaInfo, outputs: &[Option<Output>]) -> String {
    let mut tracks: Vec<String> = info
        .streams
        .iter()
        .zip(outputs)
        .filter_map(|(stream, output)| match (output.as_ref()?, stream.kind) {
            (Output::Transcode(_), _) => Some("re-encoded video".to_owned()),
            (Output::Copy { .. }, StreamKind::Video) => {
                Some(format!("{} video", stream.codec.to_uppercase()))
            }
            (Output::Copy { .. }, StreamKind::Audio) => {
                Some(format!("{} audio", stream.codec.to_uppercase()))
            }
            _ => None,
        })
        .collect();
    tracks.dedup();
    if tracks.is_empty() {
        return "these tracks".to_owned();
    }
    tracks.join(" and ")
}

fn subtitle_outputs(streams: &[StreamInfo], outputs: &[Option<Output>]) -> Vec<SubtitleOutput> {
    streams
        .iter()
        .filter(|stream| stream.kind == StreamKind::Subtitle)
        .filter_map(|stream| match outputs.get(stream.index.0) {
            Some(Some(Output::Copy {
                index,
                input_timebase,
                output_timebase,
            })) => Some(SubtitleOutput {
                input: stream.index,
                output: *index,
                input_timebase: *input_timebase,
                output_timebase: *output_timebase,
            }),
            _ => None,
        })
        .collect()
}

fn video_frame_rate(stream: &StreamInfo) -> Option<(i32, i32)> {
    match &stream.details {
        StreamDetails::Video(video) => video.frame_rate,
        _ => None,
    }
}

/// One frame of the stream, in microseconds, for packets that don't say how long they are.
fn frame_duration(info: &media::MediaInfo, stream: StreamIndex) -> Ticks {
    let rate = match info.stream(stream).map(|stream| &stream.details) {
        Some(StreamDetails::Video(video)) => video.frame_rate,
        _ => None,
    };
    match rate {
        Some((num, den)) if num > 0 && den > 0 => {
            Ticks(1_000_000 * i64::from(den) / i64::from(num))
        }
        _ => Ticks(40_000),
    }
}

pub(crate) fn is_attached_picture(stream: &StreamInfo) -> bool {
    matches!(&stream.details, StreamDetails::Video(video) if video.attached_picture)
}

/// A raw FLAC file keeps its total length in a header a stream copy can't update, so its
/// audio is decoded and encoded again: FLAC is lossless, so the samples come out the same.
pub fn rewritten_losslessly(info: &media::MediaInfo, stream: &StreamInfo) -> bool {
    stream.kind == StreamKind::Audio
        && stream.codec == "flac"
        && info.format.split(',').any(|format| format == "flac")
}

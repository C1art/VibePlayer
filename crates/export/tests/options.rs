//! Whole-export options: output kind, turn, size, audio shift, loudness, metadata,
//! subtitles and audio format. Run with `cargo test -p export -- --ignored`.

mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use cut::{CutPlan, StreamIndex, Ticks, Timebase, TrimRequest, VideoQuality};
use export::{
    AudioFormat, ExportRequest, ExportResult, LoudnessChange, MetadataKeep, OutputKind,
    OutputOptions, Segment, SizeLimit, SubtitleKeep,
};
use media::{
    AudioDecoder, AudioEdits, AudioEffects, AudioTarget, Demuxer, LoudnessMeter, Packet, Rotation,
    StreamKind,
};

use common::{fixture, output};

/// A lossless plan of `kind`'s best stream from `start` to `end` seconds.
fn plan(source: &Path, kind: StreamKind, start: f64, end: f64) -> CutPlan {
    let mut demuxer = Demuxer::open(source).unwrap();
    let stream = demuxer.best_stream(kind).unwrap();
    let timebase = demuxer.timebase(stream).unwrap();
    let origin = demuxer.info().start_time;
    let at = |seconds: f64| {
        (Ticks::from_display_seconds(seconds, Timebase::MICROS) + origin)
            .rescale(Timebase::MICROS, timebase)
    };
    let request = TrimRequest {
        stream,
        timebase,
        start: at(start),
        end: at(end),
    };
    let before = demuxer
        .keyframe_at_or_before(stream, request.start)
        .unwrap();
    request.plan(before).unwrap()
}

fn export(source: &Path, out: &Path, plan: CutPlan, options: OutputOptions) -> ExportResult {
    let request = ExportRequest {
        source: source.to_path_buf(),
        output: out.to_path_buf(),
        files: vec![vec![Segment::plain(plan)]],
        audio: AudioEdits::default(),
        quality: VideoQuality::Balanced,
        options,
    };
    export::run(&request, &AtomicBool::new(false), &|_| {}).unwrap()
}

/// Every sample of `path`'s first audio track, mixed to stereo, and its loudness.
fn audio_of(path: &Path) -> (Vec<f32>, media::Loudness) {
    let mut demuxer = Demuxer::open(path).unwrap();
    let stream = demuxer.best_stream(StreamKind::Audio).unwrap();
    demuxer.select_streams(&[stream]);
    let params = demuxer.stream_params(stream).unwrap();
    let target = AudioTarget::playback(48_000, 2);
    let mut decoder = AudioDecoder::new(params, target.clone(), AudioEffects::default()).unwrap();
    let mut meter = LoudnessMeter::new(&target).unwrap();
    let mut samples = Vec::new();
    let mut packet = Packet::new().unwrap();
    loop {
        let more = demuxer.read(&mut packet).unwrap();
        while !decoder.send(more.then_some(&packet)).unwrap() {}
        while let Some(frame) = decoder.receive().unwrap() {
            meter.push(&frame).unwrap();
            samples.extend_from_slice(frame.samples());
        }
        if !more {
            return (samples, meter.finish().unwrap());
        }
    }
}

#[test]
#[ignore]
fn a_turn_tags_the_copied_video_without_re_encoding_it() {
    // Upright to begin with: a half turn would read the same whichever way it was written.
    let source = fixture("h264_bframes.mp4");
    let out = output("turned.mp4");
    let options = OutputOptions {
        turn: Rotation::Clockwise90,
        ..OutputOptions::default()
    };
    let result = export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.0, 2.0),
        options,
    );
    assert!(result.video_encoder.is_none());
    let info = media::probe(&out).unwrap();
    assert_eq!(info.video().unwrap().1.rotation, Rotation::Clockwise90);
}

#[test]
#[ignore]
fn audio_only_leaves_the_picture_and_subtitles_behind() {
    let source = fixture("multi_audio.mkv");
    let out = output("audio.mka");
    let options = OutputOptions {
        kind: OutputKind::AudioOnly,
        ..OutputOptions::default()
    };
    export(
        &source,
        &out,
        plan(&source, StreamKind::Audio, 0.5, 2.0),
        options,
    );
    let info = media::probe(&out).unwrap();
    let kinds: Vec<StreamKind> = info.streams.iter().map(|stream| stream.kind).collect();
    assert_eq!(kinds, vec![StreamKind::Audio, StreamKind::Audio]);
}

/// Exports `source`'s audio from 0.5 to 1.5 s in `format`; returns the result and the output.
fn converted(
    source: &str,
    out: &str,
    kind: OutputKind,
    format: AudioFormat,
) -> (ExportResult, media::MediaInfo) {
    let source = fixture(source);
    let out = output(out);
    let options = OutputOptions {
        kind,
        audio_format: format,
        ..OutputOptions::default()
    };
    let result = export(
        &source,
        &out,
        plan(&source, StreamKind::Audio, 0.5, 1.5),
        options,
    );
    (result, media::probe(&out).unwrap())
}

fn audio_streams(info: &media::MediaInfo) -> Vec<&media::StreamInfo> {
    info.streams_of(StreamKind::Audio).collect()
}

#[test]
#[ignore = "needs FFmpeg with libmp3lame"]
fn a_video_s_aac_audio_comes_out_as_mp3() {
    let (result, info) = converted(
        "h264_bframes.mp4",
        "from_video.mp3",
        OutputKind::AudioOnly,
        AudioFormat::Mp3,
    );
    assert!(result.reencoded_audio);
    let audio = audio_streams(&info);
    assert_eq!(audio.len(), 1);
    assert_eq!(audio[0].codec, "mp3");
}

#[test]
#[ignore = "needs FFmpeg with libmp3lame"]
fn an_mp3_kept_as_mp3_is_copied() {
    let (result, info) = converted(
        "song.mp3",
        "copied.mp3",
        OutputKind::Video,
        AudioFormat::Mp3,
    );
    assert!(!result.reencoded_audio);
    assert_eq!(audio_streams(&info)[0].codec, "mp3");
}

#[test]
#[ignore = "needs FFmpeg with libmp3lame"]
fn surround_sound_is_mixed_down_to_stereo_mp3() {
    let (_, info) = converted(
        "surround.m4a",
        "stereo.mp3",
        OutputKind::Video,
        AudioFormat::Mp3,
    );
    let audio = audio_streams(&info);
    assert_eq!(audio[0].codec, "mp3");
    let Some(media::StreamDetails::Audio(details)) = audio.first().map(|s| &s.details) else {
        panic!("no audio details");
    };
    assert_eq!(details.channels, 2);
}

#[test]
#[ignore]
fn each_audio_format_comes_out_in_its_codec() {
    for (format, out, codec) in [
        (AudioFormat::M4a, "from_mp3.m4a", "aac"),
        (AudioFormat::Flac, "from_mp3.flac", "flac"),
        (AudioFormat::Wav, "from_mp3.wav", "pcm_s16le"),
    ] {
        let (result, info) = converted("song.mp3", out, OutputKind::Video, format);
        assert!(result.reencoded_audio, "{out}");
        let audio = audio_streams(&info);
        assert_eq!(audio.len(), 1, "{out}");
        assert_eq!(audio[0].codec, codec, "{out}");
    }
}

#[test]
#[ignore]
fn a_24_bit_flac_keeps_its_depth_as_wav() {
    let (_, info) = converted("deep.flac", "deep.wav", OutputKind::Video, AudioFormat::Wav);
    assert_eq!(audio_streams(&info)[0].codec, "pcm_s24le");
}

#[test]
#[ignore]
fn stripping_metadata_keeps_languages_but_not_titles() {
    let source = fixture("multi_audio.mkv");
    let out = output("stripped.mkv");
    let options = OutputOptions {
        metadata: MetadataKeep::Strip,
        ..OutputOptions::default()
    };
    export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.5, 2.0),
        options,
    );
    let info = media::probe(&out).unwrap();
    assert!(info.metadata.iter().all(|(key, _)| key != "title"));
    let german = info.stream(StreamIndex(2)).unwrap();
    assert_eq!(german.language.as_deref(), Some("ger"));
}

#[test]
#[ignore]
fn subtitles_mp4_cannot_carry_are_left_out_and_counted() {
    let source = fixture("multi_audio.mkv");
    let out = output("no_srt.mp4");
    let result = export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.5, 2.0),
        OutputOptions::default(),
    );
    assert_eq!(result.left_out_subtitles, 1);
    let info = media::probe(&out).unwrap();
    assert_eq!(info.streams_of(StreamKind::Subtitle).count(), 0);
    assert_eq!(info.streams_of(StreamKind::Audio).count(), 2);
}

#[test]
#[ignore]
fn dropped_subtitles_stay_out_of_a_format_that_could_hold_them() {
    let source = fixture("multi_audio.mkv");
    let out = output("no_subs.mkv");
    let options = OutputOptions {
        subtitles: SubtitleKeep::Drop,
        ..OutputOptions::default()
    };
    export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.5, 2.0),
        options,
    );
    let info = media::probe(&out).unwrap();
    assert_eq!(info.streams_of(StreamKind::Subtitle).count(), 0);
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn a_short_side_limit_scales_the_picture_down() {
    let source = fixture("h264_bframes.mp4");
    let out = output("small.mp4");
    let options = OutputOptions {
        size: SizeLimit::ShortSide(90),
        ..OutputOptions::default()
    };
    let result = export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.0, 2.0),
        options,
    );
    assert!(result.video_encoder.is_some());
    let info = media::probe(&out).unwrap();
    let (_, video) = info.video().unwrap();
    assert_eq!((video.width, video.height), (160, 90));
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn a_file_size_target_lands_near_it() {
    let source = fixture("h264_bframes.mp4");
    let out = output("sized.mp4");
    let target = 200_000;
    let options = OutputOptions {
        size: SizeLimit::FileSize(target),
        ..OutputOptions::default()
    };
    export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.0, 4.0),
        options,
    );
    let size = std::fs::metadata(&out).unwrap().len();
    assert!(
        size > target / 2 && size < target * 5 / 4,
        "{size} bytes for a {target} byte target"
    );
}

/// Matroska doesn't give its tracks' bit rates; guessing them left much of the size unused.
#[test]
#[ignore = "needs FFmpeg with libx264"]
fn a_file_size_target_counts_copied_audio_as_big_as_it_is() {
    let source = fixture("multi_audio.mkv");
    let out = output("sized.mkv");
    let target = 250_000;
    let options = OutputOptions {
        size: SizeLimit::FileSize(target),
        ..OutputOptions::default()
    };
    export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.1, 4.0),
        options,
    );
    let size = std::fs::metadata(&out).unwrap().len();
    assert!(
        size > target * 3 / 4 && size < target * 5 / 4,
        "{size} bytes for a {target} byte target"
    );
}

#[test]
#[ignore]
fn a_gif_is_drawn_at_its_size_and_rate() {
    let source = fixture("h264_bframes.mp4");
    let out = output("clip.gif");
    let options = OutputOptions {
        kind: OutputKind::Gif {
            frame_rate: 10,
            long_side: 160,
        },
        ..OutputOptions::default()
    };
    let result = export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.0, 2.0),
        options,
    );
    assert_eq!(result.video_encoder, Some("gif"));
    let info = media::probe(&out).unwrap();
    assert_eq!(info.streams.len(), 1);
    let (stream, video) = info.video().unwrap();
    assert_eq!(stream.codec, "gif");
    assert_eq!((video.width, video.height), (160, 90));
    let seconds = result.duration.display_seconds(Timebase::MICROS);
    assert!((seconds - 2.0).abs() < 0.2, "{seconds} s");
}

#[test]
#[ignore]
fn normalized_audio_reaches_the_target_or_the_peak_ceiling() {
    let source = fixture("h264_bframes.mp4");
    let out = output("normalized.mp4");
    let options = OutputOptions {
        loudness: LoudnessChange::Normalize,
        ..OutputOptions::default()
    };
    let result = export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.0, 4.0),
        options,
    );
    assert!(result.reencoded_audio && result.video_encoder.is_none());
    let (_, loudness) = audio_of(&out);
    let lufs = loudness.integrated_lufs.unwrap();
    assert!(
        (lufs + 14.0).abs() < 1.0 || (loudness.peak_db + 1.0).abs() < 1.0,
        "{lufs} LUFS, peak {} dBFS",
        loudness.peak_db
    );
}

#[test]
#[ignore]
fn audio_shifted_later_starts_that_much_after_the_picture() {
    let source = fixture("h264_bframes.mp4");
    let out = output("shifted.mp4");
    let options = OutputOptions {
        audio_shift: Ticks(500_000),
        ..OutputOptions::default()
    };
    let result = export(
        &source,
        &out,
        plan(&source, StreamKind::Video, 0.0, 2.0),
        options,
    );
    assert!(result.reencoded_audio);
    let start = |kind: StreamKind| {
        let mut demuxer = Demuxer::open(&out).unwrap();
        let stream = demuxer.best_stream(kind).unwrap();
        let timebase = demuxer.timebase(stream).unwrap();
        demuxer.select_streams(&[stream]);
        let mut packet = Packet::new().unwrap();
        let mut first = i64::MAX;
        while demuxer.read(&mut packet).unwrap() {
            first = first.min(packet.pts().unwrap().rescale(timebase, Timebase::MICROS).0);
        }
        first as f64 / 1_000_000.0
    };
    let gap = start(StreamKind::Audio) - start(StreamKind::Video);
    // Less the encoder's priming samples, which come before the audio proper.
    assert!(
        (gap - 0.5).abs() < 0.05,
        "audio starts {gap} s after the picture"
    );
}

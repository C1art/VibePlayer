//! Pieces with edits of their own: crop, speed and audio level per piece. Run with
//! `cargo test -p export -- --ignored`.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use cut::{Crop, CutPlan, Ticks, Timebase, TrimRequest, VideoQuality};
use export::{AudioSpan, ExportRequest, ExportResult, Segment};
use media::{
    AudioEdits, Decibels, Demuxer, HardwareDecoding, Packet, Speed, StreamKind, TrackEdit,
    VideoDecoder, VideoFrame, VideoOptions,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn output(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vibeplayer-per-piece-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    path
}

/// A time `seconds` into the video, in its stream's ticks.
fn at(source: &Path, seconds: f64) -> Ticks {
    let demuxer = Demuxer::open(source).unwrap();
    let stream = demuxer.best_stream(StreamKind::Video).unwrap();
    let timebase = demuxer.timebase(stream).unwrap();
    let origin = demuxer.info().start_time;
    (Ticks::from_display_seconds(seconds, Timebase::MICROS) + origin)
        .rescale(Timebase::MICROS, timebase)
}

/// A lossless plan of the video from `start` to `end` seconds, as the editor makes one.
fn plan(source: &Path, start: f64, end: f64) -> CutPlan {
    let mut demuxer = Demuxer::open(source).unwrap();
    let stream = demuxer.best_stream(StreamKind::Video).unwrap();
    let request = TrimRequest {
        stream,
        timebase: demuxer.timebase(stream).unwrap(),
        start: at(source, start),
        end: at(source, end),
    };
    let before = demuxer
        .keyframe_at_or_before(stream, request.start)
        .unwrap();
    request.plan(before).unwrap()
}

fn export(source: &Path, out: &Path, segments: Vec<Segment>) -> ExportResult {
    let request = ExportRequest {
        source: source.to_path_buf(),
        output: out.to_path_buf(),
        files: vec![segments],
        audio: AudioEdits::default(),
        quality: VideoQuality::High,
        options: export::OutputOptions::default(),
    };
    export::run(&request, &AtomicBool::new(false), &|_| {}).unwrap()
}

fn frames(path: &Path) -> Vec<VideoFrame> {
    let mut demuxer = Demuxer::open(path).unwrap();
    let stream = demuxer.best_stream(StreamKind::Video).unwrap();
    demuxer.select_streams(&[stream]);
    let options = VideoOptions {
        hardware: HardwareDecoding::Off,
        high_bit_depth: true,
        deinterlace: false,
        gpu: None,
    };
    let mut decoder = VideoDecoder::new(demuxer.stream_params(stream).unwrap(), options).unwrap();
    let mut packet = Packet::new().unwrap();
    let mut frames = Vec::new();
    loop {
        let more = demuxer.read(&mut packet).unwrap();
        decoder.send(more.then_some(&packet)).unwrap();
        while let Some(frame) = decoder.receive().unwrap() {
            frames.push(frame);
        }
        if !more {
            return frames;
        }
    }
}

/// The brightest luma in the columns from `left` up to `right`.
fn brightest(frame: &VideoFrame, left: usize, right: usize) -> u8 {
    let (plane, stride) = frame.plane(0).unwrap();
    let rows = plane.len() / stride;
    (0..rows)
        .flat_map(|y| (left..right).map(move |x| plane[y * stride + x]))
        .max()
        .unwrap()
}

fn seconds(ticks: Ticks) -> f64 {
    ticks.display_seconds(Timebase::MICROS)
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn a_differently_cropped_piece_is_fitted_into_the_first_ones_size() {
    let source = fixture("h264_bframes.mp4");
    let out = output("crops.mp4");
    let wide = Crop {
        x: 40,
        y: 20,
        width: 160,
        height: 90,
    };
    let narrow = Crop {
        x: 0,
        y: 0,
        width: 60,
        height: 90,
    };
    let segments = vec![
        Segment {
            crop: Some(wide),
            ..Segment::plain(plan(&source, 0.0, 1.0))
        },
        Segment {
            crop: Some(narrow),
            ..Segment::plain(plan(&source, 2.0, 3.0))
        },
    ];
    export(&source, &out, segments);
    let info = media::probe(&out).unwrap();
    let (_, video) = info.video().unwrap();
    assert_eq!((video.width, video.height), (160, 90));
    let written = frames(&out);
    assert!((48..=52).contains(&written.len()), "{}", written.len());
    // The narrow piece sits in the middle with black either side; the wide one fills it.
    let last = written.last().unwrap();
    assert!(brightest(last, 0, 40) <= 20);
    assert!(brightest(&written[0], 0, 40) > 20);
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn pieces_at_different_speeds_each_keep_their_own_pace() {
    let source = fixture("h264_bframes.mp4");
    let out = output("speeds.mp4");
    let segments = vec![
        Segment::plain(plan(&source, 0.0, 1.0)),
        Segment {
            speed: Speed::from_percent(200),
            ..Segment::plain(plan(&source, 2.0, 4.0))
        },
    ];
    let result = export(&source, &out, segments);
    assert!(result.video_encoder.is_some());
    assert!(
        (seconds(result.duration) - 2.0).abs() < 0.1,
        "{}",
        seconds(result.duration)
    );
}

#[test]
#[ignore]
fn a_quieter_piece_leaves_the_rest_as_loud_and_the_video_copied() {
    let source = fixture("h264_bframes.mp4");
    let out = output("levels.mp4");
    let plan = plan(&source, 0.0, 4.0);
    let audio = Demuxer::open(&source)
        .unwrap()
        .best_stream(StreamKind::Audio)
        .unwrap();
    let mut quieter = AudioEdits::default();
    quieter.set(
        audio,
        TrackEdit {
            gain: Decibels(-200),
            ..TrackEdit::default()
        },
    );
    let levels = vec![
        AudioSpan {
            start: plan.start,
            end: at(&source, 2.0),
            edits: AudioEdits::default(),
        },
        AudioSpan {
            start: at(&source, 2.0),
            end: plan.end,
            edits: quieter,
        },
    ];
    let result = export(
        &source,
        &out,
        vec![Segment {
            levels,
            ..Segment::plain(plan)
        }],
    );
    assert!(result.reencoded_audio);
    assert!(result.video_encoder.is_none());
    let stream = Demuxer::open(&out)
        .unwrap()
        .best_stream(StreamKind::Audio)
        .unwrap();
    let samples = decoded_audio(&out, stream);
    let loudness = |from: f64, to: f64| {
        let part = &samples[(from * 48_000.0) as usize..(to * 48_000.0) as usize];
        (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
    };
    let ratio = loudness(0.5, 1.5) / loudness(2.5, 3.5);
    assert!((8.0..12.5).contains(&ratio), "{ratio}");
}

/// One audio stream decoded to mono at 48 kHz.
fn decoded_audio(path: &Path, stream: cut::StreamIndex) -> Vec<f32> {
    let mut demuxer = Demuxer::open(path).unwrap();
    demuxer.select_streams(&[stream]);
    let target = media::AudioTarget {
        sample_format: "flt".into(),
        sample_rate: 48_000,
        layout: "mono".into(),
        frame_size: None,
    };
    let params = demuxer.stream_params(stream).unwrap();
    let mut decoder =
        media::AudioDecoder::new(params, target, media::AudioEffects::default()).unwrap();
    let mut packet = Packet::new().unwrap();
    let mut samples = Vec::new();
    loop {
        let more = demuxer.read(&mut packet).unwrap();
        decoder.send(more.then_some(&packet)).unwrap();
        while let Some(frame) = decoder.receive().unwrap() {
            samples.extend_from_slice(frame.samples());
        }
        if !more {
            return samples;
        }
    }
}

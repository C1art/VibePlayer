//! Exports that re-encode the whole video: crop and speed. Run with
//! `cargo test -p export -- --ignored`.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use cut::{Crop, CutPlan, Ticks, Timebase, TrimRequest, VideoQuality};
use export::{ExportRequest, ExportResult, Segment};
use media::{
    AudioEdits, Demuxer, HardwareDecoding, Packet, Speed, StreamKind, VideoDecoder, VideoFrame,
    VideoOptions,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn output(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vibeplayer-transcode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    path
}

/// A lossless plan of the video from `start` to `end` seconds, as the editor makes one.
fn plan(source: &Path, start: f64, end: f64) -> CutPlan {
    let mut demuxer = Demuxer::open(source).unwrap();
    let stream = demuxer.best_stream(StreamKind::Video).unwrap();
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

/// The crop and speed of a piece.
#[derive(Clone, Copy)]
struct Edits {
    crop: Option<Crop>,
    speed: Speed,
}

fn export(source: &Path, out: &Path, pieces: Vec<CutPlan>, edits: Edits) -> ExportResult {
    let segments = pieces.into_iter().map(|plan| Segment {
        crop: edits.crop,
        speed: edits.speed,
        ..Segment::plain(plan)
    });
    let request = ExportRequest {
        source: source.to_path_buf(),
        output: out.to_path_buf(),
        files: vec![segments.collect()],
        audio: AudioEdits::default(),
        quality: VideoQuality::High,
        options: export::OutputOptions::default(),
    };
    export::run(&request, &AtomicBool::new(false), &|_| {}).unwrap()
}

fn edits(crop: Option<Crop>, percent: u16) -> Edits {
    Edits {
        crop,
        speed: Speed::from_percent(percent),
    }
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
    while demuxer.read(&mut packet).unwrap() {
        decoder.send(Some(&packet)).unwrap();
        while let Some(frame) = decoder.receive().unwrap() {
            frames.push(frame);
        }
    }
    decoder.send(None).unwrap();
    while let Some(frame) = decoder.receive().unwrap() {
        frames.push(frame);
    }
    frames
}

/// Mean difference of the luma inside `crop` of `source` and all of `output`.
fn luma_difference(source: &VideoFrame, crop: Crop, output: &VideoFrame) -> f64 {
    let (source_plane, source_stride) = source.plane(0).unwrap();
    let (output_plane, output_stride) = output.plane(0).unwrap();
    let mut total = 0u64;
    for y in 0..crop.height as usize {
        for x in 0..crop.width as usize {
            let a = source_plane[(y + crop.y as usize) * source_stride + x + crop.x as usize];
            let b = output_plane[y * output_stride + x];
            total += u64::from(a.abs_diff(b));
        }
    }
    total as f64 / f64::from(crop.width * crop.height)
}

fn seconds(ticks: Ticks) -> f64 {
    ticks.display_seconds(Timebase::MICROS)
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn crop_keeps_the_rectangle_from_the_asked_frame() {
    let source = fixture("h264_bframes.mp4");
    let out = output("crop.mp4");
    // 0.52 s is between keyframes (every second).
    let crop = Crop {
        x: 40,
        y: 20,
        width: 160,
        height: 90,
    };
    let result = export(
        &source,
        &out,
        vec![plan(&source, 0.52, 3.0)],
        edits(Some(crop), 100),
    );
    assert!(result.video_encoder.is_some());
    let info = media::probe(&out).unwrap();
    let (_, video) = info.video().unwrap();
    assert_eq!((video.width, video.height), (160, 90));
    let written = frames(&out);
    assert!(
        (61..=63).contains(&written.len()),
        "{} frames",
        written.len()
    );
    let original = frames(&source);
    let asked = original
        .iter()
        .position(|frame| frame.pts >= Ticks(520_000))
        .unwrap();
    let first = &written[0];
    let at = luma_difference(&original[asked], crop, first);
    let before = luma_difference(&original[asked - 1], crop, first);
    let after = luma_difference(&original[asked + 1], crop, first);
    assert!(at < before && at < after, "{at} vs {before} / {after}");
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn a_sideways_video_comes_out_upright() {
    let source = fixture("rotated.mp4");
    let out = output("upright.mp4");
    let crop = Crop {
        x: 0,
        y: 10,
        width: 180,
        height: 300,
    };
    export(
        &source,
        &out,
        vec![plan(&source, 0.0, 2.0)],
        edits(Some(crop), 100),
    );
    let info = media::probe(&out).unwrap();
    let (_, video) = info.video().unwrap();
    assert_eq!((video.width, video.height), (180, 300));
    assert_eq!(video.rotation, media::Rotation::None);
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn double_speed_halves_every_stream_and_keeps_the_frame_rate() {
    let source = fixture("h264_bframes.mp4");
    let out = output("fast.mp4");
    let result = export(
        &source,
        &out,
        vec![plan(&source, 0.0, 4.0)],
        edits(None, 200),
    );
    assert!(
        (seconds(result.duration) - 2.0).abs() < 0.1,
        "{:?}",
        result.duration
    );
    let info = media::probe(&out).unwrap();
    for stream in &info.streams {
        let timebase = stream.timebase.unwrap();
        let length = stream.duration.unwrap().display_seconds(timebase);
        assert!((length - 2.0).abs() < 0.15, "{:?}: {length}", stream.kind);
    }
    let written = frames(&out);
    assert!(
        (49..=51).contains(&written.len()),
        "{} frames",
        written.len()
    );
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn half_speed_doubles_the_length_and_keeps_every_frame() {
    let source = fixture("h264_bframes.mp4");
    let out = output("slow.mkv");
    let pieces = vec![plan(&source, 0.0, 1.0), plan(&source, 2.0, 3.0)];
    let result = export(&source, &out, pieces, edits(None, 50));
    assert!(
        (seconds(result.duration) - 4.0).abs() < 0.15,
        "{:?}",
        result.duration
    );
    assert_eq!(frames(&out).len(), 50);
}

#[test]
#[ignore = "needs FFmpeg with libx265"]
fn hdr_stays_ten_bit_hevc_with_its_color() {
    let source = fixture("hdr10.mkv");
    let out = output("hdr.mkv");
    let crop = Crop {
        x: 0,
        y: 0,
        width: 160,
        height: 90,
    };
    export(
        &source,
        &out,
        vec![plan(&source, 0.0, 1.5)],
        edits(Some(crop), 100),
    );
    let info = media::probe(&out).unwrap();
    let (stream, video) = info.video().unwrap();
    assert_eq!(stream.codec, "hevc");
    assert_eq!(video.pixel_format.as_deref(), Some("yuv420p10le"));
    assert_eq!(video.color.transfer, media::Transfer::Pq);
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn subtitle_cues_keep_pace_with_a_faster_video() {
    let source = fixture("multi_audio.mkv");
    let out = output("cues.mkv");
    let piece = plan(&source, 0.1, 4.0);
    let start = piece.exact().start.display_seconds(piece.timebase);
    export(&source, &out, vec![piece], edits(None, 150));
    let cue_times = |path: &Path| {
        let mut demuxer = Demuxer::open(path).unwrap();
        let stream = demuxer.best_stream(StreamKind::Subtitle).unwrap();
        let timebase = demuxer.timebase(stream).unwrap();
        demuxer.select_streams(&[stream]);
        let mut packet = Packet::new().unwrap();
        let mut times = Vec::new();
        while demuxer.read(&mut packet).unwrap() {
            times.push(packet.pts().unwrap().display_seconds(timebase));
        }
        times
    };
    let (before, after) = (cue_times(&source), cue_times(&out));
    assert!(!before.is_empty());
    assert_eq!(before.len(), after.len());
    for (was, now) in before.iter().zip(&after) {
        assert!(((was - start) / 1.5 - now).abs() < 0.01, "{was} -> {now}");
    }
    assert_eq!(media::probe(&out).unwrap().streams.len(), 4);
}

#[test]
#[ignore = "needs FFmpeg with libx264"]
fn interlaced_video_comes_out_progressive() {
    let source = fixture("interlaced.ts");
    let out = output("progressive.ts");
    let crop = Crop {
        x: 0,
        y: 0,
        width: 320,
        height: 200,
    };
    export(
        &source,
        &out,
        vec![plan(&source, 0.5, 1.8)],
        edits(Some(crop), 100),
    );
    let info = media::probe(&out).unwrap();
    let (_, video) = info.video().unwrap();
    assert!(!video.interlaced);
    assert_eq!((video.width, video.height), (320, 200));
}

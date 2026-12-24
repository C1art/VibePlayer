//! What the export tests share: fixtures, plans, and looking inside the files written.
#![allow(dead_code, reason = "each test binary uses its own part")]

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use cut::{StreamIndex, Ticks, TrimRequest};
use export::{ExportError, ExportRequest};
use media::{AudioEdits, Decibels, Demuxer, Packet, StreamKind, TrackEdit};

pub fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// Where a test writes, cleared of an earlier run's file.
pub fn output(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vibeplayer-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    path
}

/// A plan cutting `source`'s video between two times, in seconds from its start.
pub fn plan(source: &Path, start_seconds: f64, end_seconds: f64) -> cut::CutPlan {
    plan_on(StreamKind::Video, source, start_seconds, end_seconds)
}

/// The same for files without video.
pub fn audio_plan(source: &Path, start_seconds: f64, end_seconds: f64) -> cut::CutPlan {
    plan_on(StreamKind::Audio, source, start_seconds, end_seconds)
}

fn plan_on(kind: StreamKind, source: &Path, start_seconds: f64, end_seconds: f64) -> cut::CutPlan {
    let mut demuxer = Demuxer::open(source).unwrap();
    let stream = demuxer.best_stream(kind).unwrap();
    let timebase = demuxer.timebase(stream).unwrap();
    let origin = demuxer.info().start_time;
    let at = |seconds: f64| {
        (Ticks::from_display_seconds(seconds, cut::Timebase::MICROS) + origin)
            .rescale(cut::Timebase::MICROS, timebase)
    };
    let request = TrimRequest {
        stream,
        timebase,
        start: at(start_seconds),
        end: at(end_seconds),
    };
    let keyframe = demuxer
        .keyframe_at_or_before(stream, request.start)
        .unwrap();
    request.plan(keyframe).unwrap()
}

/// The same edit on every audio track of `source`.
pub fn every_track(source: &Path, edit: TrackEdit) -> AudioEdits {
    let info = media::probe(source).unwrap();
    let mut edits = AudioEdits::default();
    for stream in info.streams_of(StreamKind::Audio) {
        edits.set(stream.index, edit);
    }
    edits
}

pub fn gain(tenths: i16) -> TrackEdit {
    TrackEdit {
        gain: Decibels(tenths),
        ..TrackEdit::default()
    }
}

pub fn export(
    source: &Path,
    out: &Path,
    plan: cut::CutPlan,
    audio: AudioEdits,
) -> Result<export::ExportResult, ExportError> {
    let levels = vec![export::AudioSpan {
        start: plan.start,
        end: plan.end,
        edits: audio.clone(),
    }];
    let request = ExportRequest {
        source: source.to_path_buf(),
        output: out.to_path_buf(),
        files: vec![vec![export::Segment {
            levels,
            ..export::Segment::plain(plan)
        }]],
        audio,
        quality: cut::VideoQuality::default(),
        options: export::OutputOptions::default(),
    };
    export::run(&request, &AtomicBool::new(false), &|_| {})
}

/// Packet payloads of the main video stream, in file order.
pub fn video_payloads(path: &Path, keep: impl Fn(&Packet) -> bool) -> Vec<Vec<u8>> {
    let mut demuxer = Demuxer::open(path).unwrap();
    let stream = demuxer.best_stream(StreamKind::Video).unwrap();
    demuxer.select_streams(&[stream]);
    let mut packet = Packet::new().unwrap();
    let mut payloads = Vec::new();
    while demuxer.read(&mut packet).unwrap() {
        if keep(&packet) {
            payloads.push(packet.data().to_vec());
        }
    }
    payloads
}

/// Packet payloads of one stream, in file order.
pub fn payloads(path: &Path, stream: StreamIndex) -> Vec<Vec<u8>> {
    let mut demuxer = Demuxer::open(path).unwrap();
    demuxer.select_streams(&[stream]);
    let mut packet = Packet::new().unwrap();
    let mut payloads = Vec::new();
    while demuxer.read(&mut packet).unwrap() {
        payloads.push(packet.data().to_vec());
    }
    payloads
}

/// One audio stream decoded to mono at 48 kHz.
pub fn decoded_audio(path: &Path, stream: StreamIndex) -> Vec<f32> {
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

/// The power of one frequency in mono samples at 48 kHz (Goertzel).
pub fn tone_power(samples: &[f32], frequency: f64) -> f64 {
    let coefficient = 2.0 * (2.0 * std::f64::consts::PI * frequency / 48_000.0).cos();
    let (mut previous, mut before) = (0.0, 0.0);
    for &sample in samples {
        let current = f64::from(sample) + coefficient * previous - before;
        before = previous;
        previous = current;
    }
    previous * previous + before * before - coefficient * previous * before
}

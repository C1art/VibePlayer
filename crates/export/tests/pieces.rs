//! Exports of several kept pieces, joined or as separate files. Run with
//! `cargo test -p export -- --ignored`.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use cut::{CutPlan, Ticks, Timebase, TrimRequest};
use export::{ExportRequest, ExportResult, PieceLayout, Segment};
use media::{
    AudioEdits, Demuxer, HardwareDecoding, Packet, StreamKind, VideoDecoder, VideoOptions,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn output(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vibeplayer-pieces-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    path
}

/// A lossless plan of the cut-on stream (video, or audio for audio files), or a smart one.
fn plan(source: &Path, start: f64, end: f64, smart: bool) -> CutPlan {
    let mut demuxer = Demuxer::open(source).unwrap();
    let audio_only = media::probe(source).unwrap().video().is_none();
    let kind = if audio_only {
        StreamKind::Audio
    } else {
        StreamKind::Video
    };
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
    if !smart {
        return request.plan(before).unwrap();
    }
    let span = demuxer.keyframes_around(stream, request.start).unwrap();
    request
        .plan_smart(span.before, span.after, &span.frame_times)
        .unwrap()
}

fn export(source: &Path, out: &Path, pieces: Vec<CutPlan>, layout: PieceLayout) -> ExportResult {
    let segments = pieces.into_iter().map(Segment::plain);
    let files = match layout {
        PieceLayout::Joined => vec![segments.collect()],
        PieceLayout::Separate => segments.map(|segment| vec![segment]).collect(),
    };
    let request = ExportRequest {
        source: source.to_path_buf(),
        output: out.to_path_buf(),
        files,
        audio: AudioEdits::default(),
        quality: cut::VideoQuality::default(),
        options: export::OutputOptions::default(),
    };
    export::run(&request, &AtomicBool::new(false), &|_| {}).unwrap()
}

/// Video packet payloads in file order.
fn video_payloads(path: &Path, keep: impl Fn(&Packet) -> bool) -> Vec<Vec<u8>> {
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

/// Display times of every decoded frame, and how many packets failed to decode.
fn decoded_times(path: &Path) -> (Vec<Ticks>, u64) {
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
    let mut times = Vec::new();
    loop {
        let more = demuxer.read(&mut packet).unwrap();
        while !decoder.send(more.then_some(&packet)).unwrap() {
            while let Some(frame) = decoder.receive().unwrap() {
                times.push(frame.pts);
            }
        }
        while let Some(frame) = decoder.receive().unwrap() {
            times.push(frame.pts);
        }
        if !more {
            return (times, decoder.skipped());
        }
    }
}

fn seconds(ticks: Ticks) -> f64 {
    ticks.display_seconds(Timebase::MICROS)
}

#[test]
#[ignore]
fn joined_pieces_copy_every_video_packet_and_play_in_order() {
    for name in ["h264_bframes.mp4", "h264_bframes.ts", "multi_audio.mkv"] {
        let source = fixture(name);
        let extension = name.rsplit('.').next().unwrap();
        let out = output(&format!("joined.{extension}"));
        let pieces = vec![
            plan(&source, 0.4, 1.5, false),
            plan(&source, 2.2, 3.5, false),
        ];
        let result = export(&source, &out, pieces.clone(), PieceLayout::Joined);
        assert_eq!(result.outputs, std::slice::from_ref(&out));
        assert!(result.reencoded_audio, "{name}: joined audio is re-encoded");
        let expected: Vec<Vec<u8>> = pieces
            .iter()
            .flat_map(|plan| {
                video_payloads(&source, |p| plan.keeps_primary(p.pts().unwrap(), p.dts()))
            })
            .collect();
        assert_eq!(video_payloads(&out, |_| true), expected, "{name}");
        // Each piece from its keyframe, and the last piece's frames shown past its end.
        let planned: f64 = pieces
            .iter()
            .map(|plan| plan.duration().display_seconds(plan.timebase))
            .sum();
        let length = seconds(result.duration);
        assert!(
            (planned - 0.05..planned + 0.25).contains(&length),
            "{name}: {length} for {planned}"
        );
        let (times, skipped) = decoded_times(&out);
        assert_eq!(skipped, 0, "{name}");
        assert!(times.windows(2).all(|pair| pair[0] < pair[1]), "{name}");
        let info = media::probe(&out).unwrap();
        assert_eq!(
            info.streams.len(),
            media::probe(&source).unwrap().streams.len()
        );
    }
}

#[test]
#[ignore]
fn smart_cut_pieces_join_frame_accurately() {
    let source = fixture("h264_bframes.mp4");
    let out = output("smart_joined.mp4");
    let pieces = vec![plan(&source, 0.5, 1.5, true), plan(&source, 2.5, 3.5, true)];
    let result = export(&source, &out, pieces, PieceLayout::Joined);
    assert!(result.reencoded_frames > 0);
    let (times, skipped) = decoded_times(&out);
    assert_eq!(skipped, 0);
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
    // 25 fps: a second from each piece, and the last piece's frames shown past its end; the
    // first piece's are squeezed out of sight before the join.
    let shown = 1 + times
        .windows(2)
        .filter(|pair| pair[1] - pair[0] > Ticks(1_000))
        .count();
    assert!((50..=53).contains(&shown), "{shown}");
}

#[test]
#[ignore]
fn separate_pieces_become_numbered_files_with_their_audio_copied() {
    let source = fixture("h264_bframes.mp4");
    let out = output("parts.mp4");
    let expected = [output("parts 1.mp4"), output("parts 2.mp4")];
    let pieces = vec![
        plan(&source, 0.0, 1.0, false),
        plan(&source, 2.0, 3.5, false),
    ];
    let result = export(&source, &out, pieces, PieceLayout::Separate);
    assert_eq!(result.outputs, expected);
    assert!(!result.reencoded_audio);
    assert!(!out.exists());
    let lengths: Vec<f64> = expected
        .iter()
        .map(|path| seconds(media::probe(path).unwrap().duration.unwrap()))
        .collect();
    assert!((0.9..1.2).contains(&lengths[0]), "{lengths:?}");
    assert!((1.4..1.7).contains(&lengths[1]), "{lengths:?}");
}

#[test]
#[ignore]
fn audio_pieces_join_to_the_sample() {
    let source = fixture("song.mp3");
    let out = output("song joined.mp3");
    let pieces = vec![
        plan(&source, 0.5, 1.5, false),
        plan(&source, 3.0, 4.25, false),
    ];
    let planned: f64 = pieces
        .iter()
        .map(|plan| plan.duration().display_seconds(plan.timebase))
        .sum();
    let result = export(&source, &out, pieces, PieceLayout::Joined);
    // MP3 adds up to a frame of padding.
    let length = seconds(result.duration);
    assert!(
        (planned..planned + 0.06).contains(&length),
        "{length} for {planned}"
    );
}

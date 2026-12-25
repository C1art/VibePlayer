//! Exports that copy packets as they are. Run with `cargo test -p export -- --ignored`.

mod common;

use cut::{StreamIndex, Ticks};
use export::ExportError;
use media::{AudioEdits, Demuxer, Packet, StreamKind, TrackEdit, TrackKeep};

use common::{every_track, export, fixture, gain, output, plan, video_payloads};

#[test]
#[ignore]
fn copied_video_packets_are_byte_identical_to_the_source() {
    let source = fixture("h264_bframes.mp4");
    let out = output("bytes.mp4");
    let plan = plan(&source, 1.3, 3.0);
    let result = export(&source, &out, plan, AudioEdits::default()).unwrap();
    assert!(!result.reencoded_audio);
    let expected = video_payloads(&source, |p| plan.keeps_primary(p.pts().unwrap(), p.dts()));
    let written = video_payloads(&out, |_| true);
    assert!(!written.is_empty());
    assert_eq!(written, expected);
    let seconds = result.duration.display_seconds(cut::Timebase::MICROS);
    assert!((1.9..2.3).contains(&seconds), "{seconds}");
    let info = media::probe(&out).unwrap();
    assert_eq!(info.video().unwrap().0.start_time, Some(Ticks::ZERO));
}

#[test]
#[ignore]
fn transport_streams_with_b_frames_start_on_the_keyframe() {
    // MPEG-TS seeks by decode time, which for a keyframe comes before its presentation time.
    let source = fixture("h264_bframes.ts");
    let out = output("bframes.ts");
    let plan = plan(&source, 1.3, 2.6);
    export(&source, &out, plan, AudioEdits::default()).unwrap();
    let expected = video_payloads(&source, |p| plan.keeps_primary(p.pts().unwrap(), p.dts()));
    assert_eq!(video_payloads(&out, |_| true), expected);
}

#[test]
#[ignore]
fn a_subtitle_running_past_the_end_stops_there() {
    // The fixture's second cue runs from 2.0 s to 3.0 s; the cut ends at 2.5 s.
    let source = fixture("multi_audio.mkv");
    let out = output("subtitle_end.mkv");
    export(
        &source,
        &out,
        plan(&source, 0.5, 2.5),
        AudioEdits::default(),
    )
    .unwrap();
    let mut demuxer = Demuxer::open(&out).unwrap();
    let stream = demuxer.best_stream(StreamKind::Subtitle).unwrap();
    let timebase = demuxer.timebase(stream).unwrap();
    demuxer.select_streams(&[stream]);
    let mut packet = Packet::new().unwrap();
    let mut last_end = Ticks::ZERO;
    while demuxer.read(&mut packet).unwrap() {
        last_end = packet.pts().unwrap() + packet.duration();
    }
    let seconds = last_end.display_seconds(timebase);
    assert!((2.4..=2.55).contains(&seconds), "{seconds}");
}

#[test]
#[ignore]
fn every_stream_survives_the_cut() {
    let source = fixture("multi_audio.mkv");
    let out = output("streams.mkv");
    export(
        &source,
        &out,
        plan(&source, 1.0, 3.5),
        AudioEdits::default(),
    )
    .unwrap();
    let info = media::probe(&out).unwrap();
    assert_eq!(info.streams.len(), 4);
    let languages: Vec<_> = info
        .streams_of(StreamKind::Audio)
        .map(|s| s.language.clone())
        .collect();
    assert_eq!(languages, [Some("eng".into()), Some("ger".into())]);
}

#[test]
#[ignore]
fn cover_art_survives_a_cut_that_starts_later() {
    let source = fixture("cover_art.mp4");
    let out = output("cover_art.mp4");
    export(
        &source,
        &out,
        plan(&source, 1.0, 1.8),
        AudioEdits::default(),
    )
    .unwrap();
    let info = media::probe(&out).unwrap();
    let pictures = info.streams.iter().filter(|stream| {
        matches!(&stream.details, media::StreamDetails::Video(video) if video.attached_picture)
    });
    assert_eq!(pictures.count(), 1);
}

#[test]
#[ignore]
fn an_unreadable_cover_is_left_behind() {
    let mut bytes = std::fs::read(fixture("cover_art.mp4")).unwrap();
    let png = bytes
        .windows(4)
        .position(|four| four == b"\x89PNG")
        .unwrap();
    bytes[png..png + 32].fill(0xFF);
    let source = output("broken_cover.mp4");
    std::fs::write(&source, bytes).unwrap();
    let out = output("without_cover.mp4");
    let changes = AudioEdits::default();
    export(&source, &out, plan(&source, 0.0, 1.0), changes).unwrap();
    assert_eq!(media::probe(&out).unwrap().streams.len(), 1);
}

#[test]
#[ignore]
fn removed_audio_leaves_only_the_other_streams_copied() {
    let source = fixture("multi_audio.mkv");
    let out = output("silent.mkv");
    let plan = plan(&source, 0.5, 3.0);
    let removed = TrackEdit {
        keep: TrackKeep::Remove,
        ..gain(60)
    };
    let changes = every_track(&source, removed);
    let result = export(&source, &out, plan, changes).unwrap();
    assert!(!result.reencoded_audio);
    let info = media::probe(&out).unwrap();
    assert_eq!(info.streams_of(StreamKind::Audio).count(), 0);
    let expected = video_payloads(&source, |p| plan.keeps_primary(p.pts().unwrap(), p.dts()));
    assert_eq!(video_payloads(&out, |_| true), expected);
}

#[test]
#[ignore]
fn removing_one_track_keeps_the_others() {
    let source = fixture("multi_audio.mkv");
    let out = output("one_track.mkv");
    let mut changes = AudioEdits::default();
    let removed = TrackEdit {
        keep: TrackKeep::Remove,
        ..TrackEdit::default()
    };
    changes.set(StreamIndex(1), removed);
    let result = export(&source, &out, plan(&source, 0.5, 3.0), changes).unwrap();
    assert!(!result.reencoded_audio);
    let info = media::probe(&out).unwrap();
    let languages: Vec<_> = info
        .streams_of(StreamKind::Audio)
        .map(|s| s.language.clone())
        .collect();
    assert_eq!(languages, [Some("ger".into())]);
}

#[test]
#[ignore]
fn interlaced_transport_streams_and_open_gop_hevc_export() {
    for (name, out) in [
        ("interlaced.ts", "cut.ts"),
        ("hevc_open_gop.mkv", "cut.mkv"),
    ] {
        let source = fixture(name);
        let out = output(out);
        export(
            &source,
            &out,
            plan(&source, 0.5, 1.8),
            AudioEdits::default(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
#[ignore]
fn the_source_is_never_overwritten() {
    let source = fixture("h264_bframes.mp4");
    let result = export(
        &source,
        &source,
        plan(&source, 0.0, 1.0),
        AudioEdits::default(),
    );
    assert!(matches!(result, Err(ExportError::WouldOverwriteSource(_))));
}

#[test]
#[ignore]
fn the_containers_pixel_shape_wins_over_the_codecs() {
    let source = fixture("pixel_shapes.mkv");
    let out = output("pixel_shapes.mp4");
    let changes = AudioEdits::default();
    export(&source, &out, plan(&source, 0.0, 0.9), changes).unwrap();
    let shape = |path: &std::path::Path| {
        let info = media::probe(path).unwrap();
        info.video().unwrap().1.sample_aspect_ratio
    };
    assert_eq!(shape(&out), shape(&source));
}

/// No format takes a track in a codec nothing knows, such as a phone's spatial audio.
#[test]
#[ignore]
fn a_track_in_an_unknown_codec_is_left_out() {
    let mut bytes = std::fs::read(fixture("h264_bframes.mp4")).unwrap();
    for label in [b"mp4a", b"esds"] {
        let at = bytes.windows(4).rposition(|found| found == label).unwrap();
        bytes[at..at + 4].copy_from_slice(b"zzzz");
    }
    let source = output("unknown_audio.mp4");
    std::fs::write(&source, bytes).unwrap();
    let out = output("known.mp4");
    let changes = AudioEdits::default();
    export(&source, &out, plan(&source, 0.0, 1.0), changes).unwrap();
    assert_eq!(media::probe(&out).unwrap().streams.len(), 1);
}

#[test]
#[ignore]
fn a_format_that_cannot_hold_the_tracks_says_so() {
    let source = fixture("hevc_open_gop.mkv");
    let out = output("opus.mov");
    let changes = AudioEdits::default();
    let error = export(&source, &out, plan(&source, 0.5, 1.8), changes).unwrap_err();
    assert_eq!(
        error.to_string(),
        "MOV files can't hold HEVC video and OPUS audio. Try MKV."
    );
}

/// MP4 drops tracks nothing was written to, which must not fail the export.
#[test]
#[ignore]
fn a_cut_where_a_track_has_nothing_still_exports() {
    let source = fixture("late_audio.mp4");
    let out = output("before-the-audio.mp4");
    let result = export(
        &source,
        &out,
        plan(&source, 0.0, 2.0),
        AudioEdits::default(),
    );
    result.unwrap();
    assert!(media::probe(&out).unwrap().video().is_some());

    let source = fixture("multi_audio.mkv");
    let out = output("no-cue.mp4");
    let result = export(
        &source,
        &out,
        plan(&source, 3.1, 4.0),
        AudioEdits::default(),
    );
    result.unwrap();
}

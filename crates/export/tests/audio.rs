//! Audio re-encoded for volume, merging or joining, and files with audio alone. Run with
//! `cargo test -p export -- --ignored`.

mod common;

use std::path::Path;

use cut::StreamIndex;
use media::{AudioEdits, Demuxer, StreamKind, TrackOutput};

use common::{
    audio_plan, decoded_audio, every_track, export, fixture, gain, output, payloads, plan,
    tone_power, video_payloads,
};

#[test]
#[ignore]
fn volume_changes_reencode_only_the_audio() {
    let source = fixture("h264_bframes.mp4");
    let out = output("louder.mp4");
    let plan = plan(&source, 0.0, 2.0);
    let changes = every_track(&source, gain(60));
    let result = export(&source, &out, plan, changes).unwrap();
    assert!(result.reencoded_audio);
    let expected = video_payloads(&source, |p| plan.keeps_primary(p.pts().unwrap(), p.dts()));
    assert_eq!(video_payloads(&out, |_| true), expected);
    let info = media::probe(&out).unwrap();
    assert_eq!(
        info.streams_of(StreamKind::Audio).next().unwrap().codec,
        "aac"
    );
}

#[test]
#[ignore]
fn editing_one_track_leaves_the_others_copied() {
    let source = fixture("multi_audio.mkv");
    let out = output("one_edited.mkv");
    let mut changes = AudioEdits::default();
    changes.set(StreamIndex(1), gain(-60));
    let result = export(&source, &out, plan(&source, 0.5, 3.0), changes).unwrap();
    assert!(result.reencoded_audio);
    let source_german = payloads(&source, StreamIndex(2));
    let copied_german = payloads(&out, StreamIndex(2));
    assert!(!copied_german.is_empty());
    assert!(copied_german.iter().all(|p| source_german.contains(p)));
    let source_english = payloads(&source, StreamIndex(1));
    let reencoded_english = payloads(&out, StreamIndex(1));
    assert!(!reencoded_english.iter().all(|p| source_english.contains(p)));
}

#[test]
#[ignore]
fn merged_tracks_become_one_track_holding_both() {
    let source = fixture("multi_audio.mkv");
    let out = output("merged.mkv");
    let plan = plan(&source, 0.5, 3.0);
    let mut changes = AudioEdits::default();
    changes.output = TrackOutput::Merged;
    let result = export(&source, &out, plan, changes).unwrap();
    assert!(result.reencoded_audio);
    let info = media::probe(&out).unwrap();
    let audio: Vec<_> = info.streams_of(StreamKind::Audio).collect();
    assert_eq!(audio.len(), 1);
    assert_eq!(audio[0].language.as_deref(), Some("eng"));
    let expected = video_payloads(&source, |p| plan.keeps_primary(p.pts().unwrap(), p.dts()));
    assert_eq!(video_payloads(&out, |_| true), expected);
    let samples = decoded_audio(&out, audio[0].index);
    // The cut starts on the keyframe at 0, so it runs three seconds, as copied audio would.
    assert!(
        (143_000..146_000).contains(&samples.len()),
        "{}",
        samples.len()
    );
    // The English track is a 440 Hz tone and the German one 880 Hz: the mix holds both.
    let middle = &samples[24_000..72_000];
    let (low, high) = (tone_power(middle, 440.0), tone_power(middle, 880.0));
    let between = tone_power(middle, 660.0);
    assert!(
        low > between * 100.0 && high > between * 100.0,
        "{low} {high} {between}"
    );
}

#[test]
#[ignore]
fn audio_files_are_cut_with_their_cover_and_tags() {
    let source = fixture("song.mp3");
    let out = output("song.mp3");
    let plan = audio_plan(&source, 1.0, 3.0);
    let result = export(&source, &out, plan, AudioEdits::default()).unwrap();
    assert!(!result.reencoded_audio);
    assert!(
        (1.9..2.1).contains(&(result.duration.0 as f64 / 1e6)),
        "{:?}",
        result.duration
    );
    let info = media::probe(&out).unwrap();
    let title = info
        .metadata
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("title"));
    assert_eq!(title.map(|(_, v)| v.as_str()), Some("Test Song"));
    assert!(media::cover_art(&out, 64).unwrap().is_some());
    let source_frames = payloads(&source, StreamIndex(0));
    let copied = payloads(&out, StreamIndex(0));
    assert!(copied.len() > 70);
    assert!(copied.iter().all(|frame| source_frames.contains(frame)));
}

#[test]
#[ignore]
fn flac_cuts_are_rewritten_bit_for_bit_with_the_right_length() {
    let source = fixture("deep.flac");
    let out = output("deep.flac");
    let result = export(
        &source,
        &out,
        audio_plan(&source, 1.0, 2.0),
        AudioEdits::default(),
    )
    .unwrap();
    // A stream copy would keep the source's three-second length in the FLAC header.
    assert!(
        (0.95..1.05).contains(&(result.duration.0 as f64 / 1e6)),
        "{:?}",
        result.duration
    );
    let info = media::probe(&out).unwrap();
    let (_, audio) = info
        .streams_of(StreamKind::Audio)
        .find_map(|s| match &s.details {
            media::StreamDetails::Audio(audio) => Some((s, audio.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(audio.sample_format.as_deref(), Some("s32"));
    let source_samples = decoded_audio(&source, StreamIndex(0));
    let cut_samples = decoded_audio(&out, StreamIndex(0));
    let start = source_samples
        .windows(64)
        .position(|w| w == &cut_samples[..64])
        .expect("the cut's samples come from the source");
    assert_eq!(
        &source_samples[start..start + cut_samples.len()],
        &cut_samples[..]
    );
}

#[test]
#[ignore]
fn a_wav_without_a_named_layout_can_have_its_volume_changed() {
    let source = fixture("tone.wav");
    let out = output("tone.wav");
    let changes = every_track(&source, gain(30));
    let result = export(&source, &out, audio_plan(&source, 0.5, 2.5), changes).unwrap();
    assert!(result.reencoded_audio);
    assert!(
        (1.9..2.1).contains(&(result.duration.0 as f64 / 1e6)),
        "{:?}",
        result.duration
    );
}

#[test]
#[ignore]
fn reencoded_audio_is_cut_to_the_sample() {
    let source = fixture("h264_bframes.mp4");
    let out = output("trimmed_audio.mp4");
    let changes = every_track(&source, gain(-30));
    export(&source, &out, plan(&source, 1.0, 3.0), changes).unwrap();
    let stream = Demuxer::open(&out)
        .unwrap()
        .best_stream(StreamKind::Audio)
        .unwrap();
    let samples = decoded_audio_samples(&out, stream);
    // Two seconds at 48 kHz; AAC can't end mid-frame, so allow the padding of one frame.
    assert!((96_000..96_000 + 1_024).contains(&samples), "{samples}");
}

#[test]
#[ignore]
fn reencoded_audio_in_matroska_keeps_its_length() {
    // Matroska's millisecond timebase differs from the sample rate, unlike MP4's audio.
    let source = fixture("multi_audio.mkv");
    let out = output("trimmed_audio.mkv");
    let changes = every_track(&source, gain(-30));
    export(&source, &out, plan(&source, 0.5, 3.0), changes).unwrap();
    let info = media::probe(&out).unwrap();
    for stream in info.streams_of(StreamKind::Audio) {
        let samples = decoded_audio_samples(&out, stream.index);
        assert!((143_000..146_000).contains(&samples), "{samples}");
    }
}

fn decoded_audio_samples(path: &Path, stream: StreamIndex) -> u64 {
    decoded_audio(path, stream).len() as u64
}

/// AC-3 calls its layout `5.1(side)`, which has six channels like any other 5.1.
#[test]
#[ignore]
fn merged_surround_tracks_keep_their_channels_and_length() {
    let source = fixture("two_surround.mkv");
    let out = output("merged_surround.mkv");
    let mut changes = AudioEdits::default();
    changes.output = TrackOutput::Merged;
    export(&source, &out, plan(&source, 0.1, 2.0), changes).unwrap();
    let info = media::probe(&out).unwrap();
    let merged = info.streams_of(StreamKind::Audio).next().unwrap();
    let samples = decoded_audio(&out, merged.index);
    assert!(
        (93_000..99_000).contains(&samples.len()),
        "{}",
        samples.len()
    );
    let middle = &samples[24_000..72_000];
    let between = tone_power(middle, 660.0);
    for tone in [440.0, 880.0] {
        assert!(tone_power(middle, tone) > between * 100.0, "{tone} Hz");
    }
}

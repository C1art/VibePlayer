//! Every way of exporting or showing a video keeps its colors, however they are stored.

use std::path::Path;

use cut::{Crop, Ticks};
use export::{OutputKind, OutputOptions, Segment, smart_cut_support};
use media::{AudioEdits, ColorRange, Matrix, Speed, ThumbnailExtractor};

mod common;
use common::{fixture, output, plan};

/// What the flat fixtures show.
const GREEN: [u8; 3] = [16, 160, 64];
const FLAT: [&str; 3] = ["full_range.mp4", "untagged_hd.mp4", "rgb.mkv"];

/// The color in the middle of a video, as a snapshot saves it.
fn color_of(path: &Path) -> [u8; 3] {
    let mut extractor = ThumbnailExtractor::open(path, u32::MAX).unwrap();
    let image = extractor.extract_exact(Ticks(300_000)).unwrap().unwrap();
    let middle = (image.height / 2 * image.width + image.width / 2) as usize * 4;
    [0, 1, 2].map(|channel| image.pixels[middle + channel])
}

fn assert_color(actual: [u8; 3], expected: [u8; 3], tolerance: u8, what: &str) {
    let close = actual
        .iter()
        .zip(expected)
        .all(|(&a, e)| a.abs_diff(e) <= tolerance);
    assert!(close, "{what}: {actual:?} instead of {expected:?}");
}

fn export(source: &Path, out: &Path, segment: Segment, options: OutputOptions) {
    let request = export::ExportRequest {
        source: source.to_path_buf(),
        output: out.to_path_buf(),
        files: vec![vec![segment]],
        audio: AudioEdits::default(),
        quality: cut::VideoQuality::High,
        options,
    };
    export::run(&request, &false.into(), &|_| {}).unwrap();
}

#[test]
#[ignore = "decodes media"]
fn stills_show_the_right_colors() {
    for name in FLAT {
        assert_color(color_of(&fixture(name)), GREEN, 2, name);
    }
    // 203 nits is SDR white; the player's tone mapping leaves it room for highlights.
    let white = color_of(&fixture("hdr_white.mkv"));
    assert_color(white, [194; 3], 2, "HDR");
}

#[test]
#[ignore = "decodes media"]
fn re_encoded_video_keeps_its_colors_and_names_them() {
    for name in FLAT {
        let source = fixture(name);
        let out = output(&format!("color_{name}"));
        let mut segment = Segment::plain(plan(&source, 0.0, 1.5));
        segment.crop = Some(Crop {
            x: 0,
            y: 0,
            width: 80,
            height: 60,
        });
        segment.speed = Speed::from_percent(150);
        export(&source, &out, segment, OutputOptions::default());
        assert_color(color_of(&out), GREEN, 2, name);
        let info = media::probe(&out).unwrap();
        let color = info.video().unwrap().1.color;
        // Players guess the matrix of an untagged video by its size, which has changed.
        assert_eq!(color.matrix, Matrix::Bt709, "{name}");
        let full = name == "full_range.mp4";
        assert_eq!(color.range == ColorRange::Full, full, "{name}");
    }
}

#[test]
#[ignore = "decodes media"]
fn gifs_keep_the_colors() {
    let gif = |name: &str, expected: [u8; 3]| {
        let source = fixture(name);
        let out = output(&format!("color_{name}.gif"));
        let options = OutputOptions {
            kind: OutputKind::Gif {
                frame_rate: 10,
                long_side: 80,
            },
            ..OutputOptions::default()
        };
        let segment = Segment::plain(plan(&source, 0.0, 0.8));
        export(&source, &out, segment, options);
        assert_color(color_of(&out), expected, 3, name);
    };
    for name in FLAT {
        gif(name, GREEN);
    }
    gif("hdr_white.mkv", [194; 3]);
}

#[test]
fn rgb_video_is_not_offered_a_smart_cut() {
    let info = media::probe(&fixture("rgb.mkv")).unwrap();
    let stream = info.video().unwrap().0.index;
    assert!(smart_cut_support(&info, stream).is_err());
    let info = media::probe(&fixture("full_range.mp4")).unwrap();
    let stream = info.video().unwrap().0.index;
    assert_eq!(smart_cut_support(&info, stream), Ok(()));
}

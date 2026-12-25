//! Which FFmpeg encoders a re-encode tries, and how each is set up.

use cut::VideoQuality;

use super::TargetCodec;

impl TargetCodec {
    /// GPU encoders first: NVIDIA, Intel, AMD; the CPU encoder last.
    pub(super) fn encoders(self) -> &'static [&'static str] {
        match self {
            TargetCodec::H264 => &["h264_nvenc", "h264_qsv", "h264_amf", "libx264"],
            TargetCodec::Hevc => &["hevc_nvenc", "hevc_qsv", "hevc_amf", "libx265"],
            TargetCodec::Vp9 => &["libvpx-vp9"],
            TargetCodec::Gif => &["gif"],
        }
    }
}

pub(super) fn pixel_format_for(encoder: &str, high_bit_depth: bool) -> &'static str {
    if encoder == "gif" {
        return "pal8";
    }
    match (encoder.starts_with("lib"), high_bit_depth) {
        (true, false) => "yuv420p",
        (true, true) => "yuv420p10le",
        (false, false) => "nv12",
        (false, true) => "p010le",
    }
}

/// Constant-quality settings per encoder, tuned so each quality level looks alike across
/// encoders.
pub(super) fn encoder_options(encoder: &str, quality: VideoQuality) -> Vec<(&'static str, String)> {
    let pick = |values: [u8; 3]| {
        let index = match quality {
            VideoQuality::High => 0,
            VideoQuality::Balanced => 1,
            VideoQuality::Small => 2,
        };
        values[index].to_string()
    };
    match encoder {
        "libx264" => vec![("preset", "medium".into()), ("crf", pick([18, 22, 27]))],
        "libx265" => vec![
            ("preset", "medium".into()),
            ("crf", pick([20, 24, 29])),
            (
                "x265-params",
                format!("log-level=error:pools={}", encoder_threads()),
            ),
        ],
        "libvpx-vp9" => vec![
            ("crf", pick([30, 34, 40])),
            ("b", "0".into()),
            ("row-mt", "1".into()),
            ("cpu-used", "4".into()),
        ],
        name if name.ends_with("_nvenc") => vec![
            ("preset", "p5".into()),
            ("rc", "vbr".into()),
            ("cq", pick([19, 24, 30])),
            ("b", "0".into()),
        ],
        name if name.ends_with("_qsv") => vec![
            ("preset", "medium".into()),
            ("global_quality", pick([20, 25, 30])),
        ],
        name if name.ends_with("_amf") => vec![
            ("rc", "cqp".into()),
            ("qp_i", pick([19, 24, 30])),
            ("qp_p", pick([21, 26, 32])),
            ("quality", "balanced".into()),
        ],
        _ => Vec::new(),
    }
}

/// Average-bit-rate settings per encoder, for a file of about a given size.
pub(super) fn bit_rate_options(encoder: &str, bit_rate: u64) -> Vec<(&'static str, String)> {
    let mut options = vec![
        ("b", bit_rate.to_string()),
        ("maxrate", (bit_rate * 3 / 2).to_string()),
        ("bufsize", (bit_rate * 2).to_string()),
    ];
    match encoder {
        "libx264" => options.push(("preset", "medium".into())),
        "libx265" => {
            options.push(("preset", "medium".into()));
            options.push((
                "x265-params",
                format!("log-level=error:pools={}", encoder_threads()),
            ));
        }
        "libvpx-vp9" => {
            options.push(("row-mt", "1".into()));
            options.push(("cpu-used", "4".into()));
        }
        name if name.ends_with("_nvenc") => {
            options.push(("preset", "p5".into()));
            options.push(("rc", "vbr".into()));
        }
        name if name.ends_with("_qsv") => options.push(("preset", "medium".into())),
        name if name.ends_with("_amf") => options.push(("rc", "vbr_peak".into())),
        _ => {}
    }
    options
}

/// Half the cores, so a re-encode leaves the machine (and playback) responsive.
pub(super) fn encoder_threads() -> usize {
    std::thread::available_parallelism().map_or(2, |cores| (cores.get() / 2).max(1))
}

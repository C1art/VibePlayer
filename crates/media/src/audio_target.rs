/// Layouts for common device channel counts, in the speaker order Windows uses for them.
const PLAYBACK_LAYOUTS: [(u16, &str); 9] = [
    (1, "mono"),
    (2, "stereo"),
    (3, "2.1"),
    (4, "quad"),
    (5, "5.0(side)"),
    (6, "5.1"),
    (7, "6.1"),
    (8, "7.1"),
    (12, "7.1.4"),
];

/// The channels of a layout without a name, which FFmpeg takes only spelled out.
const CHANNELS_IN_ORDER: [&str; 18] = [
    "FL", "FR", "FC", "LFE", "BL", "BR", "FLC", "FRC", "BC", "SL", "SR", "TC", "TFL", "TFC", "TFR",
    "TBL", "TBC", "TBR",
];

/// The sample format, rate and channel layout audio must come out in.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AudioTarget {
    /// FFmpeg sample format name, e.g. `flt` for interleaved `f32`.
    pub sample_format: String,
    pub sample_rate: u32,
    /// FFmpeg channel layout description, e.g. `stereo` or `5.1`.
    pub layout: String,
    /// Exact samples per frame, for encoders that require it.
    pub frame_size: Option<u32>,
}

impl AudioTarget {
    /// Interleaved `f32` for an output device with `channels` channels.
    pub fn playback(sample_rate: u32, channels: u16) -> AudioTarget {
        // The device reads exactly `channels` samples per frame, so the layout must match.
        let layout = PLAYBACK_LAYOUTS
            .iter()
            .find(|(count, _)| *count == channels)
            .map_or_else(
                || {
                    let named = CHANNELS_IN_ORDER.iter().take(usize::from(channels.max(1)));
                    named.copied().collect::<Vec<_>>().join("+")
                },
                |(_, name)| (*name).into(),
            );
        AudioTarget {
            sample_format: "flt".into(),
            sample_rate,
            layout,
            frame_size: None,
        }
    }

    pub fn channel_count(&self) -> u16 {
        crate::ffi::layout_channels(&self.layout).unwrap_or(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_layouts_have_the_device_channel_count() {
        for channels in 1..=18 {
            assert_eq!(
                AudioTarget::playback(48_000, channels).channel_count(),
                channels
            );
        }
    }

    #[test]
    fn surround_layouts_count_all_their_channels() {
        let mut target = AudioTarget::playback(48_000, 2);
        for (layout, channels) in [
            ("5.1(side)", 6),
            ("5.0", 5),
            ("7.1(wide)", 8),
            ("3 channels", 3),
        ] {
            target.layout = layout.into();
            assert_eq!(target.channel_count(), channels, "{layout}");
        }
    }
}

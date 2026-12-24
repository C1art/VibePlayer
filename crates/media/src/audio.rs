use std::fmt::Write;
use std::mem;

use cut::{Ticks, Timebase};

use crate::ffi::{CodecContext, FilterGraph, FilterMedia, Frame, Packet, Received, StreamParams};
use crate::{MediaError, Sound};

/// Playback speed as a percentage; 100 is normal speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Speed(u16);

impl Speed {
    pub const NORMAL: Speed = Speed(100);
    pub const MIN: Speed = Speed(25);
    pub const MAX: Speed = Speed(400);

    pub fn from_percent(percent: u16) -> Speed {
        Speed(percent.clamp(Self::MIN.0, Self::MAX.0))
    }

    pub fn percent(self) -> u16 {
        self.0
    }

    /// Scales a media duration to the wall-clock time it takes at this speed.
    pub fn media_to_wall(self, media: Ticks) -> Ticks {
        Ticks(media.0.saturating_mul(100) / i64::from(self.0))
    }

    /// Scales elapsed wall-clock time to how far media advances at this speed.
    pub fn wall_to_media(self, wall: Ticks) -> Ticks {
        Ticks(wall.0.saturating_mul(i64::from(self.0)) / 100)
    }

    /// `atempo` stages, each kept within the filter's 0.5–2.0 sweet spot.
    fn atempo_chain(self) -> String {
        let mut remaining = f64::from(self.0) / 100.0;
        let mut chain = String::new();
        while remaining < 0.5 {
            chain.push_str("atempo=0.5,");
            remaining /= 0.5;
        }
        while remaining > 2.0 {
            chain.push_str("atempo=2.0,");
            remaining /= 2.0;
        }
        if (remaining - 1.0).abs() > f64::EPSILON {
            let _ = write!(chain, "atempo={remaining:.4},");
        }
        chain
    }
}

/// Gain in tenths of a decibel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Decibels(pub i16);

/// A three-band equalizer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Equalizer {
    pub bass: Decibels,
    pub mid: Decibels,
    pub treble: Decibels,
}

impl Equalizer {
    pub fn is_flat(&self) -> bool {
        *self == Equalizer::default()
    }

    /// The filters, each with `options` (e.g. `:enable=...`) added.
    fn filters(&self, options: &str) -> String {
        let mut chain = String::new();
        let db = |gain: Decibels| f32::from(gain.0) / 10.0;
        if self.bass.0 != 0 {
            let _ = write!(chain, "bass=g={:.1}:f=100{options},", db(self.bass));
        }
        if self.mid.0 != 0 {
            let _ = write!(
                chain,
                "equalizer=f=1000:t=o:w=1.5:g={:.1}{options},",
                db(self.mid)
            );
        }
        if self.treble.0 != 0 {
            let _ = write!(chain, "treble=g={:.1}:f=6000{options},", db(self.treble));
        }
        chain
    }
}

/// Volume and EQ over a stretch of the source, for export: from the first time to the second
/// in absolute microseconds. They change at the first frame past a boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelSpan {
    pub from: Ticks,
    pub to: Ticks,
    pub gain: Decibels,
    pub equalizer: Equalizer,
    pub sound: Sound,
}

/// Gain and EQ filters that each act only inside their span, measured on the input timeline.
fn span_filters(spans: &[LevelSpan]) -> String {
    let mut chain = String::new();
    for span in spans {
        let seconds = |ticks: Ticks| ticks.0 as f64 / 1_000_000.0;
        let enable = format!(
            ":enable='gte(t,{:.6})*lt(t,{:.6})'",
            seconds(span.from),
            seconds(span.to)
        );
        chain.push_str(&span.equalizer.filters(&enable));
        if span.sound == Sound::Muted {
            let _ = write!(chain, "volume=0{enable},");
        } else if span.gain.0 != 0 {
            let _ = write!(
                chain,
                "volume={:.1}dB{enable},",
                f32::from(span.gain.0) / 10.0
            );
        }
    }
    chain
}

/// Changes applied to decoded audio before output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AudioEffects {
    pub speed: Speed,
    /// Fixed gain for export; playback volume is applied live by the output instead.
    pub gain: Decibels,
    pub equalizer: Equalizer,
    pub sound: Sound,
    /// For export: keeps only the samples from the first to the second time (absolute
    /// microseconds), cutting inside frames where they fall.
    pub trim: Option<(Ticks, Ticks)>,
}

impl Default for AudioEffects {
    fn default() -> AudioEffects {
        AudioEffects {
            speed: Speed::NORMAL,
            gain: Decibels(0),
            equalizer: Equalizer::default(),
            sound: Sound::On,
            trim: None,
        }
    }
}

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

/// A block of filtered audio.
pub struct AudioFrame {
    frame: Frame,
    /// Presentation time of the first sample in microseconds, on the media timeline.
    pub pts: Option<Ticks>,
}

impl AudioFrame {
    pub(crate) fn from_frame(frame: Frame, pts: Option<Ticks>) -> AudioFrame {
        AudioFrame { frame, pts }
    }

    /// Interleaved samples; empty unless the target format is `flt`.
    pub fn samples(&self) -> &[f32] {
        self.frame.interleaved_f32()
    }

    pub fn sample_count(&self) -> usize {
        self.frame.sample_count()
    }

    /// Restamps the frame, e.g. into an encoder's timebase.
    pub fn set_pts(&mut self, pts: Ticks) {
        self.frame.set_pts(Some(pts));
    }

    pub(crate) fn frame(&self) -> &Frame {
        &self.frame
    }
}

struct ActiveFilter {
    graph: FilterGraph,
    key: (u32, i32, String),
    output_timebase: Timebase,
    /// Media time of the first frame pushed in, in microseconds. `atempo` stamps its output
    /// from here at wall-clock pace, so this is needed to get back to media time.
    origin: Option<Ticks>,
    speed: Speed,
}

impl ActiveFilter {
    /// Converts an output timestamp back to media time, undoing `atempo`'s stretch.
    fn media_time(&self, output: Ticks) -> Ticks {
        match self.origin {
            Some(origin) if self.speed != Speed::NORMAL => {
                origin + self.speed.wall_to_media(output - origin)
            }
            _ => output,
        }
    }
}

/// Decodes one audio stream and converts it to an [`AudioTarget`] with [`AudioEffects`].
pub struct AudioDecoder {
    params: StreamParams,
    codec: CodecContext,
    target: AudioTarget,
    effects: AudioEffects,
    /// Replace the effects' gain and EQ when set.
    levels: Vec<LevelSpan>,
    filter: Option<ActiveFilter>,
    filter_drained: bool,
    decoded: Frame,
    filtered: Frame,
    skipped: u64,
}

impl AudioDecoder {
    pub fn new(
        params: StreamParams,
        target: AudioTarget,
        effects: AudioEffects,
    ) -> Result<AudioDecoder, MediaError> {
        Ok(AudioDecoder {
            codec: CodecContext::decoder(&params, None)?,
            params,
            target,
            effects,
            levels: Vec::new(),
            filter: None,
            filter_drained: false,
            decoded: Frame::new()?,
            filtered: Frame::new()?,
            skipped: 0,
        })
    }

    pub fn target(&self) -> &AudioTarget {
        &self.target
    }

    pub fn effects(&self) -> AudioEffects {
        self.effects
    }

    /// Takes effect from the next decoded frame; buffered samples keep the old effects.
    pub fn set_effects(&mut self, effects: AudioEffects) {
        if effects != self.effects {
            self.effects = effects;
            self.filter = None;
        }
    }

    /// Gain and EQ that change over the source, in place of the effects' own. Set before
    /// decoding starts.
    pub fn set_levels(&mut self, levels: Vec<LevelSpan>) {
        if levels != self.levels {
            self.levels = levels;
            self.filter = None;
        }
    }

    /// Feeds a packet, or `None` at the end of the stream. Returns `false` when frames must be
    /// received first. Bad packets are skipped.
    pub fn send(&mut self, packet: Option<&Packet>) -> Result<bool, MediaError> {
        match self.codec.send_packet(packet) {
            Ok(accepted) => Ok(accepted),
            Err(_) => {
                self.skipped += 1;
                Ok(true)
            }
        }
    }

    pub fn receive(&mut self) -> Result<Option<AudioFrame>, MediaError> {
        loop {
            if let Some(filter) = &mut self.filter
                && filter.graph.pull(&mut self.filtered)? == Received::Output
            {
                let frame = mem::replace(&mut self.filtered, Frame::new()?);
                let pts = frame.filtered_pts().map(|pts| {
                    filter.media_time(pts.rescale(filter.output_timebase, Timebase::MICROS))
                });
                return Ok(Some(AudioFrame { frame, pts }));
            }
            match self.codec.receive_frame(&mut self.decoded) {
                Ok(Received::Output) => {
                    if self.filter_decoded().is_err() {
                        self.skipped += 1;
                        self.filter = None;
                    }
                }
                Ok(Received::Again) => return Ok(None),
                Ok(Received::Eof) => {
                    if self.filter_drained {
                        return Ok(None);
                    }
                    self.filter_drained = true;
                    if let Some(filter) = &mut self.filter {
                        filter.graph.push(None)?;
                    }
                }
                Err(_) => self.skipped += 1,
            }
        }
    }

    pub fn flush(&mut self) {
        self.codec.flush();
        self.filter = None;
        self.filter_drained = false;
    }

    fn filter_decoded(&mut self) -> Result<(), MediaError> {
        let key = (
            self.decoded.sample_rate(),
            self.decoded.format(),
            self.decoded.channel_layout_description(),
        );
        if self.filter.as_ref().is_none_or(|f| f.key != key) {
            self.filter = Some(self.build_filter(key)?);
        }
        let timebase = self.params.timebase();
        match &mut self.filter {
            Some(filter) => {
                if filter.origin.is_none() {
                    filter.origin = self
                        .decoded
                        .pts()
                        .map(|pts| pts.rescale(timebase, Timebase::MICROS));
                }
                filter.graph.push(Some(&self.decoded))
            }
            None => Ok(()),
        }
    }

    fn build_filter(&self, key: (u32, i32, String)) -> Result<ActiveFilter, MediaError> {
        let (rate, format, layout) = &key;
        let format_name = crate::ffi::sample_format_name(*format)
            .ok_or_else(|| MediaError::Unsupported(format!("sample format #{format}")))?;
        let layout = if layout.is_empty() { "stereo" } else { layout };
        let timebase = self.params.timebase();
        let source_args = format!(
            "time_base={}/{}:sample_rate={rate}:sample_fmt={format_name}:channel_layout={layout}",
            timebase.num(),
            timebase.den()
        );
        let mut description = String::new();
        if let Some((start, end)) = self.effects.trim {
            // atrim counts in samples at the input rate, before anything restamps them.
            let samples = Timebase::new(1, i64::from((*rate).max(1))).unwrap_or(Timebase::MICROS);
            let _ = write!(
                description,
                "atrim=start_pts={}:end_pts={},",
                start.rescale(Timebase::MICROS, samples).0,
                end.rescale(Timebase::MICROS, samples).0
            );
        }
        // Spans are timed on the source, so they go before `atempo` restamps the frames.
        description.push_str(&span_filters(&self.levels));
        if self.effects.speed != Speed::NORMAL {
            // `atempo` closes up gaps in the source, and what follows would play early.
            description.push_str("aresample=async=1,");
        }
        description.push_str(&self.effects.speed.atempo_chain());
        description.push_str(&self.effects.equalizer.filters(""));
        if self.effects.sound == Sound::Muted {
            description.push_str("volume=0,");
        } else if self.effects.gain.0 != 0 {
            let _ = write!(
                description,
                "volume={:.1}dB,",
                f32::from(self.effects.gain.0) / 10.0
            );
        }
        let _ = write!(
            description,
            "aresample={},aformat=sample_fmts={}:sample_rates={}:channel_layouts={}",
            self.target.sample_rate,
            self.target.sample_format,
            self.target.sample_rate,
            self.target.layout
        );
        let mut graph = FilterGraph::new(FilterMedia::Audio, &source_args, &description)?;
        if let Some(size) = self.target.frame_size {
            graph.set_sink_frame_size(size);
        }
        Ok(ActiveFilter {
            output_timebase: graph.sink_timebase().unwrap_or(timebase),
            graph,
            key,
            origin: None,
            speed: self.effects.speed,
        })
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

    #[test]
    fn speed_conversions_are_inverse_at_any_speed() {
        let fast = Speed::from_percent(150);
        assert_eq!(fast.media_to_wall(Ticks(3_000_000)), Ticks(2_000_000));
        assert_eq!(fast.wall_to_media(Ticks(2_000_000)), Ticks(3_000_000));
    }

    #[test]
    fn speed_is_clamped_to_supported_range() {
        assert_eq!(Speed::from_percent(10), Speed::MIN);
        assert_eq!(Speed::from_percent(1000), Speed::MAX);
    }

    #[test]
    fn atempo_chain_splits_extreme_speeds_into_stages() {
        assert_eq!(Speed::NORMAL.atempo_chain(), "");
        assert_eq!(
            Speed::from_percent(25).atempo_chain(),
            "atempo=0.5,atempo=0.5000,"
        );
        assert_eq!(
            Speed::from_percent(400).atempo_chain(),
            "atempo=2.0,atempo=2.0000,"
        );
        assert_eq!(Speed::from_percent(150).atempo_chain(), "atempo=1.5000,");
    }
}

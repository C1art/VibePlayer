use ffmpeg_sys_next as sys;

use super::{codec_name, pixel_format_name, string_from};
use crate::color::ColorInfo;
use crate::{Rotation, StreamKind};

/// A borrowed view of a stream's codec parameters.
#[derive(Clone, Copy)]
pub struct CodecParams<'a> {
    raw: &'a sys::AVCodecParameters,
}

impl<'a> CodecParams<'a> {
    pub(super) fn from_raw(raw: &'a sys::AVCodecParameters) -> CodecParams<'a> {
        CodecParams { raw }
    }

    pub fn kind(&self) -> StreamKind {
        match self.raw.codec_type {
            sys::AVMediaType::AVMEDIA_TYPE_VIDEO => StreamKind::Video,
            sys::AVMediaType::AVMEDIA_TYPE_AUDIO => StreamKind::Audio,
            sys::AVMediaType::AVMEDIA_TYPE_SUBTITLE => StreamKind::Subtitle,
            _ => StreamKind::Other,
        }
    }

    pub fn codec_name(&self) -> String {
        codec_name(self.raw.codec_id)
    }

    pub fn codec_long_name(&self) -> Option<String> {
        // SAFETY: avcodec_descriptor_get returns a static descriptor or null.
        let descriptor = unsafe { sys::avcodec_descriptor_get(self.raw.codec_id).as_ref() }?;
        // SAFETY: descriptor names are static strings.
        unsafe { string_from(descriptor.long_name) }
    }

    pub fn profile_name(&self) -> Option<String> {
        // SAFETY: avcodec_profile_name returns a static string or null.
        unsafe {
            string_from(sys::avcodec_profile_name(
                self.raw.codec_id,
                self.raw.profile,
            ))
        }
    }

    pub fn is_bitmap_subtitle(&self) -> bool {
        // SAFETY: avcodec_descriptor_get returns a static descriptor or null.
        unsafe { sys::avcodec_descriptor_get(self.raw.codec_id).as_ref() }
            .is_some_and(|d| d.props & sys::AV_CODEC_PROP_BITMAP_SUB != 0)
    }

    pub fn width(&self) -> u32 {
        u32::try_from(self.raw.width).unwrap_or(0)
    }

    pub fn height(&self) -> u32 {
        u32::try_from(self.raw.height).unwrap_or(0)
    }

    pub fn pixel_format_name(&self) -> Option<String> {
        if self.kind() != StreamKind::Video {
            return None;
        }
        pixel_format_name(self.raw.format)
    }

    pub fn is_rgb(&self) -> bool {
        super::is_rgb_format(self.raw.format)
    }

    pub fn bits_per_raw_sample(&self) -> Option<u32> {
        u32::try_from(self.raw.bits_per_raw_sample)
            .ok()
            .filter(|&b| b > 0)
    }

    /// Whether samples have more than 8 bits.
    pub fn is_high_bit_depth(&self) -> bool {
        self.bits_per_raw_sample().is_some_and(|bits| bits > 8)
            || super::format_descriptor(self.raw.format)
                .is_some_and(|descriptor| descriptor.comp[0].depth > 8)
    }

    pub fn sample_aspect_ratio(&self) -> Option<(i32, i32)> {
        let ratio = self.raw.sample_aspect_ratio;
        (ratio.num > 0 && ratio.den > 0).then_some((ratio.num, ratio.den))
    }

    pub fn is_interlaced(&self) -> bool {
        !matches!(
            self.raw.field_order,
            sys::AVFieldOrder::AV_FIELD_PROGRESSIVE | sys::AVFieldOrder::AV_FIELD_UNKNOWN
        )
    }

    /// The turn the stream's display matrix asks for, if it has one.
    pub fn rotation(&self) -> Rotation {
        let count = self.raw.nb_coded_side_data;
        // SAFETY: `coded_side_data` holds `nb_coded_side_data` entries owned by the parameters;
        // the lookup returns one of them or null.
        let side_data = unsafe {
            sys::av_packet_side_data_get(
                self.raw.coded_side_data,
                count,
                sys::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
            )
            .as_ref()
        };
        let Some(side_data) = side_data else {
            return Rotation::None;
        };
        // A display matrix is nine 32-bit integers.
        if side_data.data.is_null() || side_data.size < 9 * size_of::<i32>() {
            return Rotation::None;
        }
        // SAFETY: the buffer is at least nine `i32`s long, checked above; FFmpeg allocates
        // side data suitably aligned.
        let degrees = unsafe { sys::av_display_rotation_get(side_data.data.cast::<i32>()) };
        Rotation::from_counterclockwise_degrees(degrees)
    }

    pub fn color(&self) -> ColorInfo {
        super::color::color_info(
            self.raw.color_space,
            self.raw.color_primaries,
            self.raw.color_trc,
            self.raw.color_range,
        )
    }

    pub fn sample_rate(&self) -> u32 {
        u32::try_from(self.raw.sample_rate).unwrap_or(0)
    }

    pub fn channel_count(&self) -> u32 {
        u32::try_from(self.raw.ch_layout.nb_channels).unwrap_or(0)
    }

    pub fn channel_layout_description(&self) -> String {
        // SAFETY: the parameters' channel layout is initialized (zeroed for non-audio streams).
        unsafe { super::describe_layout(&self.raw.ch_layout) }
    }

    pub fn sample_format_name(&self) -> Option<String> {
        if self.kind() != StreamKind::Audio {
            return None;
        }
        super::sample_format_name(self.raw.format)
    }

    pub fn bit_rate(&self) -> Option<u64> {
        u64::try_from(self.raw.bit_rate).ok().filter(|&b| b > 0)
    }

    /// Codec setup data, e.g. an H.264 `avcC` record with SPS and PPS.
    pub fn extradata(&self) -> &'a [u8] {
        let len = usize::try_from(self.raw.extradata_size).unwrap_or(0);
        if self.raw.extradata.is_null() || len == 0 {
            return &[];
        }
        // SAFETY: FFmpeg guarantees `extradata_size` readable bytes at `extradata`, owned by
        // the parameters, which outlive `'a`.
        unsafe { std::slice::from_raw_parts(self.raw.extradata, len) }
    }

    pub(super) fn raw(&self) -> &'a sys::AVCodecParameters {
        self.raw
    }
}

//! Opens video encoders for whole re-encodes (crop, speed).

use std::ffi::c_int;
use std::ptr;

use cut::Timebase;
use ffmpeg_sys_next as sys;

use super::{CodecContext, CodecParams, c_string, check, rational};
use crate::{ColorRange, Matrix, MediaError};

/// Everything a whole-video encoder needs up front, before the first frame.
pub struct VideoEncoderSpec<'a> {
    pub width: u32,
    pub height: u32,
    pub pixel_format: &'a str,
    pub timebase: Timebase,
    pub frame_rate: Option<(i32, i32)>,
    pub sample_aspect_ratio: (i32, i32),
    pub matrix: Matrix,
    pub range: ColorRange,
    /// Keyframe interval in frames.
    pub gop: i32,
    pub threads: usize,
    pub global_header: bool,
    pub options: &'a [(&'a str, &'a str)],
}

impl CodecContext {
    /// Opens the encoder named `name`, copying primaries and transfer from `source`. Fails when
    /// FFmpeg lacks it or, for GPU encoders, when no capable GPU answers.
    pub fn open_video_encoder(
        name: &str,
        source: &CodecParams<'_>,
        spec: &VideoEncoderSpec<'_>,
    ) -> Result<CodecContext, MediaError> {
        let name_c = c_string(name)?;
        // SAFETY: the name is NUL-terminated; returns a static codec or null.
        let encoder = unsafe { sys::avcodec_find_encoder_by_name(name_c.as_ptr()) };
        if encoder.is_null() {
            return Err(MediaError::NoEncoder(name.to_owned()));
        }
        let format_c = c_string(spec.pixel_format)?;
        // SAFETY: the name is NUL-terminated.
        let format = unsafe { sys::av_get_pix_fmt(format_c.as_ptr()) };
        if format == sys::AVPixelFormat::AV_PIX_FMT_NONE {
            return Err(MediaError::Unsupported(spec.pixel_format.to_owned()));
        }
        let mut context = CodecContext::allocate(encoder)?;
        let raw = context.as_mut_ptr();
        let params = source.raw();
        let mut dictionary = ptr::null_mut();
        // SAFETY: the context is unopened and exclusively ours; option strings are
        // NUL-terminated; the dictionary is freed after opening whatever happens.
        unsafe {
            (*raw).width = c_int::try_from(spec.width).unwrap_or(0);
            (*raw).height = c_int::try_from(spec.height).unwrap_or(0);
            (*raw).pix_fmt = format;
            (*raw).time_base = rational(spec.timebase);
            if let Some((num, den)) = spec.frame_rate {
                (*raw).framerate = sys::AVRational { num, den };
            }
            let (aspect_num, aspect_den) = spec.sample_aspect_ratio;
            (*raw).sample_aspect_ratio = sys::AVRational {
                num: aspect_num.max(0),
                den: aspect_den.max(1),
            };
            (*raw).color_range = super::color::color_range(spec.range);
            // The source's own tag where it means the same, e.g. PAL's BT.601.
            (*raw).colorspace = match super::color::color_space(spec.matrix) {
                Some(space) if source.color().matrix != spec.matrix => space,
                _ => params.color_space,
            };
            (*raw).color_primaries = params.color_primaries;
            (*raw).color_trc = params.color_trc;
            (*raw).chroma_sample_location = params.chroma_location;
            (*raw).gop_size = spec.gop.max(1);
            (*raw).thread_count = c_int::try_from(spec.threads).unwrap_or(1);
            if spec.global_header {
                (*raw).flags |= sys::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            }
            for (key, value) in spec.options {
                let (key, value) = (c_string(key)?, c_string(value)?);
                sys::av_dict_set(&mut dictionary, key.as_ptr(), value.as_ptr(), 0);
            }
            let code = sys::avcodec_open2(raw, encoder, &mut dictionary);
            sys::av_dict_free(&mut dictionary);
            check(code, "avcodec_open2")?;
        }
        Ok(context)
    }

    /// Opens the still-image encoder `name` (e.g. `png`) for `width` × `height` pictures in
    /// `pixel_format`.
    pub fn open_image_encoder(
        name: &str,
        width: u32,
        height: u32,
        pixel_format: &str,
    ) -> Result<CodecContext, MediaError> {
        let name_c = c_string(name)?;
        // SAFETY: the name is NUL-terminated; returns a static codec or null.
        let encoder = unsafe { sys::avcodec_find_encoder_by_name(name_c.as_ptr()) };
        if encoder.is_null() {
            return Err(MediaError::NoEncoder(name.to_owned()));
        }
        let format_c = c_string(pixel_format)?;
        // SAFETY: the name is NUL-terminated.
        let format = unsafe { sys::av_get_pix_fmt(format_c.as_ptr()) };
        if format == sys::AVPixelFormat::AV_PIX_FMT_NONE {
            return Err(MediaError::Unsupported(pixel_format.to_owned()));
        }
        let mut context = CodecContext::allocate(encoder)?;
        let raw = context.as_mut_ptr();
        // SAFETY: the context is unopened and exclusively ours.
        unsafe {
            (*raw).width = c_int::try_from(width).unwrap_or(0);
            (*raw).height = c_int::try_from(height).unwrap_or(0);
            (*raw).pix_fmt = format;
            (*raw).time_base = sys::AVRational { num: 1, den: 25 };
            check(
                sys::avcodec_open2(raw, encoder, ptr::null_mut()),
                "avcodec_open2",
            )?;
        }
        Ok(context)
    }
}

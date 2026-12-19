//! Opening audio encoders, trying the sample formats, rates and channel layouts they accept.

use std::ffi::c_int;
use std::ptr;

use ffmpeg_sys_next as sys;

use super::{CodecContext, CodecParams, check, codec_name};
use crate::MediaError;

/// The channels an audio encoder is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Source,
    Stereo,
}

/// What an audio encoder is opened with.
#[derive(Clone, Copy)]
struct AudioShape {
    format: sys::AVSampleFormat,
    sample_rate: c_int,
    layout: Layout,
}
impl CodecContext {
    /// Opens an audio encoder producing a stream like `source`: `codec` when given, otherwise
    /// the source's own codec. Tries the sample formats and rates encoders commonly accept.
    pub fn audio_encoder(
        source: &CodecParams<'_>,
        codec: Option<&str>,
        bit_rate: u64,
        global_header: bool,
    ) -> Result<CodecContext, MediaError> {
        let encoder = match codec {
            Some(name) => {
                let name_c = super::c_string(name)?;
                // SAFETY: the name is NUL-terminated; returns a static codec or null.
                unsafe { sys::avcodec_find_encoder_by_name(name_c.as_ptr()) }
            }
            // SAFETY: returns a static codec or null.
            None => unsafe { sys::avcodec_find_encoder(source.raw().codec_id) },
        };
        if encoder.is_null() {
            let wanted = codec.map_or_else(|| source.codec_name(), str::to_owned);
            return Err(MediaError::NoEncoder(wanted));
        }
        use sys::AVSampleFormat as F;
        // The source's own format first: a 24-bit FLAC or WAV must not come out as 16-bit.
        let own = super::sample_format(source.raw().format);
        let formats: Vec<F> = own
            .into_iter()
            .chain([
                F::AV_SAMPLE_FMT_FLTP,
                F::AV_SAMPLE_FMT_FLT,
                F::AV_SAMPLE_FMT_S16P,
                F::AV_SAMPLE_FMT_S16,
                F::AV_SAMPLE_FMT_S32P,
                F::AV_SAMPLE_FMT_S32,
            ])
            .collect();
        let rates = [source.raw().sample_rate, 48_000];
        // Encoders limited to two channels (MP3) get surround sound mixed down to stereo.
        let layouts = if source.raw().ch_layout.nb_channels > 2 {
            &[Layout::Source, Layout::Stereo][..]
        } else {
            &[Layout::Source][..]
        };
        let mut last_error = MediaError::NoEncoder(codec_name(source.raw().codec_id));
        for &layout in layouts {
            for rate in rates.into_iter().filter(|&r| r > 0) {
                for &format in &formats {
                    match Self::try_open_audio_encoder(
                        encoder,
                        source,
                        AudioShape {
                            format,
                            sample_rate: rate,
                            layout,
                        },
                        bit_rate,
                        global_header,
                    ) {
                        Ok(context) => return Ok(context),
                        Err(error) => last_error = error,
                    }
                }
            }
        }
        Err(last_error)
    }

    fn try_open_audio_encoder(
        encoder: *const sys::AVCodec,
        source: &CodecParams<'_>,
        shape: AudioShape,
        bit_rate: u64,
        global_header: bool,
    ) -> Result<CodecContext, MediaError> {
        let AudioShape {
            format,
            sample_rate,
            layout,
        } = shape;
        let mut context = CodecContext::allocate(encoder)?;
        let raw = context.as_mut_ptr();
        // SAFETY: the context is unopened and exclusively ours; the source layout is initialized.
        unsafe {
            check(
                sys::av_channel_layout_copy(&mut (*raw).ch_layout, &source.raw().ch_layout),
                "av_channel_layout_copy",
            )?;
            // A layout with no named order ("2 channels", common in WAV files) can't be asked
            // for by name when converting to it: use the standard one for that many channels.
            let channels = (*raw).ch_layout.nb_channels;
            if layout == Layout::Stereo {
                sys::av_channel_layout_uninit(&mut (*raw).ch_layout);
                sys::av_channel_layout_default(&mut (*raw).ch_layout, 2);
            } else if channels <= 0 {
                sys::av_channel_layout_default(&mut (*raw).ch_layout, 2);
            } else if (*raw).ch_layout.order == sys::AVChannelOrder::AV_CHANNEL_ORDER_UNSPEC {
                sys::av_channel_layout_uninit(&mut (*raw).ch_layout);
                sys::av_channel_layout_default(&mut (*raw).ch_layout, channels);
            }
            (*raw).sample_fmt = format;
            // Lossless encoders (FLAC) keep the source's bit depth inside a wider format.
            (*raw).bits_per_raw_sample = source.raw().bits_per_raw_sample;
            (*raw).sample_rate = sample_rate;
            (*raw).time_base = sys::AVRational {
                num: 1,
                den: sample_rate,
            };
            (*raw).bit_rate = i64::try_from(bit_rate).unwrap_or(i64::MAX);
            if global_header {
                (*raw).flags |= sys::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            }
            check(
                sys::avcodec_open2(raw, encoder, ptr::null_mut()),
                "avcodec_open2",
            )?;
        }
        Ok(context)
    }
}

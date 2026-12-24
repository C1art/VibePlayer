//! Whole-video re-encoding for crop and speed: turns the picture upright, crops it, and
//! encodes it on the GPU when an encoder opens there, else on the CPU.

use std::collections::VecDeque;

use cut::{Crop, Ticks, Timebase, VideoQuality};

use crate::ffi::{
    CodecContext, CodecParams, FilterGraph, FilterMedia, Frame, Packet, Received, StreamParams,
    VideoEncoderSpec, picture_args,
};
use crate::tone_map::ToneMap;
use crate::{ColorInfo, ColorRange, Matrix, MediaError, Rotation, VideoFrame};

mod encoders;
mod gif;

use encoders::{bit_rate_options, encoder_options, encoder_threads, pixel_format_for};
use gif::GifPainter;
pub use gif::GifStyle;

/// The codec a re-encode produces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetCodec {
    H264,
    Hevc,
    Vp9,
    Gif,
}

impl TargetCodec {
    /// HEVC for HEVC or high-bit-depth sources (GPU H.264 encoders are 8-bit only), VP9 for
    /// WebM, else H.264.
    pub fn for_source(source: &StreamParams, extension: &str) -> TargetCodec {
        if extension.eq_ignore_ascii_case("gif") {
            TargetCodec::Gif
        } else if extension.eq_ignore_ascii_case("webm") {
            TargetCodec::Vp9
        } else if source.view().codec_name() == "hevc" || source.view().is_high_bit_depth() {
            TargetCodec::Hevc
        } else {
            TargetCodec::H264
        }
    }
}

/// A limit on the picture's size, keeping its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaxSize {
    /// "720p": the shorter side, so tall phone video gets the same detail as wide video.
    ShortSide(u32),
    LongSide(u32),
}

/// What a re-encode does to the picture and how hard it compresses.
#[derive(Clone, Debug)]
pub struct TranscodeSettings {
    pub codec: TargetCodec,
    pub quality: VideoQuality,
    /// Aims for this many bits a second instead of a steady quality, to hit a file size.
    pub bit_rate: Option<u64>,
    /// A turn on top of the source's own, before cropping.
    pub turn: Rotation,
    /// Pictures bigger than this (after cropping) are scaled down to it.
    pub max_size: Option<MaxSize>,
    /// For [`TargetCodec::Gif`].
    pub gif: Option<GifStyle>,
    /// Of the upright picture; `None` keeps all of it. Sets the output's size: pictures
    /// cropped otherwise later are fitted inside it.
    pub crop: Option<Crop>,
    /// Frames per second of the output, when known.
    pub frame_rate: Option<(i32, i32)>,
    /// What encoded packets are stamped in.
    pub timebase: Timebase,
    pub global_header: bool,
}

pub struct VideoTranscoder {
    codec: CodecContext,
    encoder: &'static str,
    pixel_format: &'static str,
    rotation: Rotation,
    gif: Option<GifPainter>,
    crop: Option<Crop>,
    /// What the output is tagged with.
    matrix: Matrix,
    range: ColorRange,
    /// Of the output picture.
    size: (u32, u32),
    timebase: Timebase,
    filter: Option<FilterGraph>,
    filtered: Frame,
    pending: VecDeque<Packet>,
}

impl VideoTranscoder {
    /// Opens the first encoder that works for `source`'s picture after `settings`.
    pub fn open(
        source: &StreamParams,
        settings: &TranscodeSettings,
    ) -> Result<VideoTranscoder, MediaError> {
        let view = source.view();
        let rotation = view.rotation().then(settings.turn);
        let (width, height) = upright_size(view.width(), view.height(), rotation);
        let crop = settings.crop.filter(|crop| !crop.is_full(width, height));
        let (width, height) = crop.map_or((width, height), |crop| (crop.width, crop.height));
        let (width, height) = limited_size(width, height, settings.max_size);
        let sample_aspect_ratio = match view.sample_aspect_ratio() {
            Some((num, den)) if rotation.is_sideways() => (den, num),
            Some(ratio) => ratio,
            None => (1, 1),
        };
        let gop = settings.frame_rate.map_or(60, |(num, den)| {
            i32::try_from(i64::from(num) * 2 / i64::from(den.max(1))).unwrap_or(60)
        });
        let high_bit_depth = source.view().is_high_bit_depth();
        let (matrix, range) = output_color(&view);
        let mut last_error = MediaError::NoEncoder(format!("{:?}", settings.codec));
        for &encoder in settings.codec.encoders() {
            let pixel_format = pixel_format_for(encoder, high_bit_depth);
            let options = match settings.bit_rate {
                Some(bit_rate) => bit_rate_options(encoder, bit_rate),
                None => encoder_options(encoder, settings.quality),
            };
            let options: Vec<(&str, &str)> = options
                .iter()
                .map(|(key, value)| (*key, value.as_str()))
                .collect();
            let spec = VideoEncoderSpec {
                width,
                height,
                pixel_format,
                timebase: settings.timebase,
                frame_rate: settings.frame_rate,
                sample_aspect_ratio,
                matrix,
                range,
                gop: gop.max(1),
                threads: encoder_threads(),
                global_header: settings.global_header,
                options: &options,
            };
            match CodecContext::open_video_encoder(encoder, &view, &spec) {
                Ok(codec) => {
                    return Ok(VideoTranscoder {
                        codec,
                        encoder,
                        pixel_format,
                        rotation,
                        gif: settings.gif.clone().map(GifPainter::new).transpose()?,
                        matrix,
                        range,
                        crop,
                        size: (width, height),
                        timebase: settings.timebase,
                        filter: None,
                        filtered: Frame::new()?,
                        pending: VecDeque::new(),
                    });
                }
                Err(error) => last_error = error,
            }
        }
        Err(last_error)
    }

    /// The FFmpeg encoder in use, e.g. `h264_nvenc`.
    pub fn encoder_name(&self) -> &'static str {
        self.encoder
    }

    /// Whether the GPU encodes.
    pub fn is_hardware(&self) -> bool {
        !self.encoder.starts_with("lib")
    }

    pub(crate) fn codec_mut(&mut self) -> &mut CodecContext {
        &mut self.codec
    }

    /// Crops the frames sent from now on to `crop` instead, scaled to fit the output's size
    /// with black bars where its shape differs.
    pub fn set_crop(&mut self, crop: Option<Crop>) -> Result<(), MediaError> {
        if crop != self.crop {
            self.drain_filter()?;
            self.crop = crop;
        }
        Ok(())
    }

    /// Feeds a decoded frame shown at `pts` (in the settings' timebase), or `None` at the
    /// end. Pictures that change size mid-stream get a new filter.
    pub fn send(&mut self, frame: Option<(&mut VideoFrame, Ticks)>) -> Result<(), MediaError> {
        match frame {
            Some((frame, pts)) => {
                let color = frame.color;
                let raw = frame.frame_mut();
                raw.set_pts(Some(pts));
                // Its duration is in the source's timebase, not `pts`'s; filters set their own.
                raw.set_duration(Ticks::ZERO);
                if self.filter.is_none() {
                    self.filter = Some(self.build_filter(raw, color)?);
                }
                let filter = self.filter.as_mut().ok_or(MediaError::OutOfMemory)?;
                if filter.push(Some(raw)).is_err() {
                    // The input changed shape; start a graph that fits it.
                    self.drain_filter()?;
                    let mut filter = self.build_filter(raw, color)?;
                    filter.push(Some(raw))?;
                    self.filter = Some(filter);
                }
                self.pull_filtered()
            }
            None => {
                self.drain_filter()?;
                encode(&mut self.codec, &mut self.pending, None)
            }
        }
    }

    /// The next encoded packet, stamped in the settings' timebase. `false` when none is ready.
    pub fn receive(&mut self, packet: &mut Packet) -> Result<bool, MediaError> {
        if let Some(next) = self.pending.pop_front() {
            *packet = next;
            return Ok(true);
        }
        Ok(self.codec.receive_packet(packet)? == Received::Output)
    }

    fn drain_filter(&mut self) -> Result<(), MediaError> {
        if let Some(filter) = &mut self.filter {
            filter.push(None)?;
            self.pull_filtered()?;
        }
        self.filter = None;
        Ok(())
    }

    fn pull_filtered(&mut self) -> Result<(), MediaError> {
        while let Some(filter) = &mut self.filter
            && filter.pull(&mut self.filtered)? == Received::Output
        {
            // `fps` restamps frames in its own timebase.
            if let Some(timebase) = filter.sink_timebase()
                && timebase != self.timebase
            {
                let pts = self
                    .filtered
                    .filtered_pts()
                    .map(|pts| pts.rescale(timebase, self.timebase));
                self.filtered.set_pts(pts);
                let duration = self.filtered.duration().rescale(timebase, self.timebase);
                self.filtered.set_duration(duration);
            }
            self.filtered.clear_picture_type();
            let picture = match &mut self.gif {
                Some(gif) => gif.paint(&self.filtered)?,
                None => &self.filtered,
            };
            encode(&mut self.codec, &mut self.pending, Some(picture))?;
            self.filtered.unref();
        }
        Ok(())
    }

    fn build_filter(
        &mut self,
        source: &Frame,
        color: ColorInfo,
    ) -> Result<FilterGraph, MediaError> {
        let mut chain = match self.rotation {
            Rotation::None => String::new(),
            Rotation::Clockwise90 => "transpose=clock,".to_owned(),
            Rotation::Half => "hflip,vflip,".to_owned(),
            Rotation::Clockwise270 => "transpose=cclock,".to_owned(),
        };
        let upright = upright_size(source.width(), source.height(), self.rotation);
        let mut shown = upright;
        if let Some(crop) = self.crop {
            let crop = crop.fitted(upright.0, upright.1);
            chain.push_str(&format!(
                "crop={}:{}:{}:{}:exact=1,",
                crop.width, crop.height, crop.x, crop.y
            ));
            shown = (crop.width, crop.height);
        }
        if shown != self.size {
            let (width, height) = self.size;
            chain.push_str(&format!(
                "scale={width}:{height}:force_original_aspect_ratio=decrease:\
                 force_divisible_by=2,pad={width}:{height}:-1:-1:color=black,"
            ));
        }
        match &mut self.gif {
            Some(gif) => {
                let tone_map = ToneMap::for_picture(color, source.mastering_luminance());
                chain.push_str(&gif.expect(color, tone_map));
            }
            None => {
                // Left to itself FFmpeg would squeeze a full range picture into the limited one,
                // and convert one without a matrix to BT.601.
                let target = ColorInfo {
                    matrix: self.matrix,
                    range: self.range,
                    ..color
                };
                chain.push_str(&format!(
                    "scale={}:{},format=pix_fmts={}",
                    color.scale_input(),
                    target.scale_output(),
                    self.pixel_format
                ));
            }
        }
        FilterGraph::new(
            FilterMedia::Video,
            &picture_args(source, self.timebase)?,
            &chain,
        )
    }
}

/// What a re-encode of `source` is tagged with. RGB becomes ordinary BT.709 video. The matrix is
/// always named: players guess it from the size, which a crop or a smaller size changes.
fn output_color(source: &CodecParams<'_>) -> (Matrix, ColorRange) {
    if source.is_rgb() {
        return (Matrix::Bt709, ColorRange::Limited);
    }
    let color = source.color().resolved(source.height());
    let full_range_format = source
        .pixel_format_name()
        .is_some_and(|name| name.starts_with("yuvj"));
    let range = if full_range_format {
        ColorRange::Full
    } else {
        color.range
    };
    (color.matrix, range)
}

/// Sends a frame, or `None` to drain, setting aside packets the encoder needs taken first.
fn encode(
    codec: &mut CodecContext,
    pending: &mut VecDeque<Packet>,
    frame: Option<&Frame>,
) -> Result<(), MediaError> {
    while !codec.send_frame(frame)? {
        let mut packet = Packet::new()?;
        if codec.receive_packet(&mut packet)? != Received::Output {
            return Err(MediaError::Unsupported("encoder stalled".into()));
        }
        pending.push_back(packet);
    }
    Ok(())
}

fn upright_size(width: u32, height: u32, rotation: Rotation) -> (u32, u32) {
    if rotation.is_sideways() {
        (height, width)
    } else {
        (width, height)
    }
}

/// `width` × `height` scaled down to fit `limit` if bigger, keeping its shape; even sides.
fn limited_size(width: u32, height: u32, limit: Option<MaxSize>) -> (u32, u32) {
    let side = match limit {
        Some(MaxSize::ShortSide(max)) => (width.min(height), max),
        Some(MaxSize::LongSide(max)) => (width.max(height), max),
        None => return (width, height),
    };
    let (current, max) = side;
    if current <= max || max == 0 {
        return (width, height);
    }
    let even = |value: u32| {
        let scaled =
            (u64::from(value) * u64::from(max) + u64::from(current) / 2) / u64::from(current);
        u32::try_from(scaled.div_ceil(2).max(1) * 2).unwrap_or(u32::MAX)
    };
    (even(width), even(height))
}

#[cfg(test)]
mod tests {
    use super::{MaxSize, limited_size};

    #[test]
    fn a_size_limit_scales_down_keeping_the_shape_and_even_sides() {
        let p720 = Some(MaxSize::ShortSide(720));
        assert_eq!(limited_size(1920, 1080, p720), (1280, 720));
        assert_eq!(limited_size(1080, 1920, p720), (720, 1280));
        assert_eq!(limited_size(640, 360, p720), (640, 360));
        assert_eq!(
            limited_size(1080, 1920, Some(MaxSize::LongSide(480))),
            (270, 480)
        );
        assert_eq!(
            limited_size(1000, 563, Some(MaxSize::LongSide(480))),
            (480, 270)
        );
    }
}

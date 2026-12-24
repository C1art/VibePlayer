use std::path::Path;

use cut::{StreamIndex, Ticks, Timebase};

use crate::ffi::{
    CodecContext, FilterGraph, FilterMedia, Frame, MasteringLuminance, Packet, Received,
    is_rgb_format, picture_args,
};
use crate::tone_map::ToneMap;
use crate::{ColorInfo, ColorRange, Demuxer, Matrix, MediaError, Rotation, StreamKind};

/// A small straight-alpha RGBA image with tightly packed rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// What a filter was made for: a change needs a new one.
#[derive(PartialEq)]
struct PictureKey {
    size: (u32, u32),
    format: i32,
    sample_aspect: (i32, i32),
    color: ColorInfo,
    luminance: MasteringLuminance,
}

struct Filter {
    key: PictureKey,
    graph: FilterGraph,
    /// For HDR and wide-gamut pictures.
    tone_map: Option<ToneMap>,
}

/// Grabs keyframe previews from a file, independently of playback.
pub struct ThumbnailExtractor {
    demuxer: Demuxer,
    stream: StreamIndex,
    timebase: Timebase,
    codec: CodecContext,
    /// The file's start time in microseconds; positions asked for are relative to it.
    origin: Ticks,
    max_width: u32,
    rotation: Rotation,
    filter: Option<Filter>,
    stream_color: ColorInfo,
    packet: Packet,
    decoded: Frame,
    scaled: Frame,
}

impl ThumbnailExtractor {
    pub fn open(path: &Path, max_width: u32) -> Result<ThumbnailExtractor, MediaError> {
        let mut demuxer = Demuxer::open(path)?;
        let stream = demuxer
            .best_stream(StreamKind::Video)
            .ok_or_else(|| MediaError::Unsupported("no video stream".into()))?;
        demuxer.select_streams(&[stream]);
        let params = demuxer.stream_params(stream)?;
        let origin = demuxer.input().start_time().unwrap_or(Ticks::ZERO);
        Ok(ThumbnailExtractor {
            origin,
            timebase: params.timebase(),
            codec: CodecContext::decoder(&params, None)?,
            demuxer,
            stream,
            max_width: max_width.max(16),
            rotation: params.view().rotation(),
            filter: None,
            stream_color: params.view().color(),
            packet: Packet::new()?,
            decoded: Frame::new()?,
            scaled: Frame::new()?,
        })
    }

    /// The file's duration in microseconds, if the container says.
    pub fn duration(&self) -> Option<Ticks> {
        self.demuxer.input().duration()
    }

    /// The keyframe at or before `at` (microseconds from the start of the file), scaled to fit
    /// the maximum width at the picture's display aspect, then turned upright.
    pub fn extract(&mut self, at: Ticks) -> Result<Option<RgbaImage>, MediaError> {
        let target = (at + self.origin).rescale(Timebase::MICROS, self.timebase);
        self.demuxer.seek_stream(self.stream, target)?;
        self.codec.flush();
        let mut packets_read = 0;
        while packets_read < 500 {
            if !self.demuxer.read(&mut self.packet)? {
                self.codec.send_packet(None)?;
            } else {
                packets_read += 1;
                if self.packet.stream_index() != self.stream {
                    continue;
                }
                if self.codec.send_packet(Some(&self.packet)).is_err() {
                    continue;
                }
            }
            match self.codec.receive_frame(&mut self.decoded) {
                Ok(Received::Output) => return self.scale().map(Some),
                Ok(Received::Eof) => return Ok(None),
                Ok(Received::Again) | Err(_) => {}
            }
        }
        Ok(None)
    }

    /// The frame shown at `at` (microseconds from the start of the file), decoded exactly
    /// rather than the keyframe before it, scaled and turned like [`Self::extract`].
    pub fn extract_exact(&mut self, at: Ticks) -> Result<Option<RgbaImage>, MediaError> {
        let target = (at + self.origin).rescale(Timebase::MICROS, self.timebase);
        // A frame stamped a hair early still counts as the one on screen.
        let tolerance = Ticks(1_000).rescale(Timebase::MICROS, self.timebase);
        self.demuxer.seek_stream(self.stream, target)?;
        self.codec.flush();
        let mut ended = false;
        for _ in 0..20_000 {
            if !ended {
                if self.demuxer.read(&mut self.packet)? {
                    if self.packet.stream_index() != self.stream {
                        continue;
                    }
                    if self.codec.send_packet(Some(&self.packet)).is_err() {
                        continue;
                    }
                } else {
                    ended = true;
                    self.codec.send_packet(None)?;
                }
            }
            loop {
                match self.codec.receive_frame(&mut self.decoded) {
                    Ok(Received::Output) => {
                        if self
                            .decoded
                            .pts()
                            .is_none_or(|pts| pts + tolerance >= target)
                        {
                            return self.scale().map(Some);
                        }
                    }
                    Ok(Received::Eof) => return Ok(None),
                    Ok(Received::Again) | Err(_) => break,
                }
            }
        }
        Ok(None)
    }

    fn scale(&mut self) -> Result<RgbaImage, MediaError> {
        let frame = &self.decoded;
        let color = frame.color().or(self.stream_color).resolved(frame.height());
        let color = if is_rgb_format(frame.format()) {
            ColorInfo {
                matrix: Matrix::Rgb,
                range: ColorRange::Full,
                ..color
            }
        } else {
            color
        };
        let luminance = frame.mastering_luminance();
        let key = PictureKey {
            size: (frame.width(), frame.height()),
            format: frame.format(),
            sample_aspect: frame.sample_aspect_ratio(),
            color,
            luminance,
        };
        if self.filter.as_ref().is_none_or(|filter| filter.key != key) {
            let (width, height) =
                thumbnail_size(key.size.0, key.size.1, key.sample_aspect, self.max_width);
            let turn = match self.rotation {
                Rotation::None => "",
                Rotation::Clockwise90 => ",transpose=clock",
                Rotation::Half => ",hflip,vflip",
                Rotation::Clockwise270 => ",transpose=cclock",
            };
            let tone_map = ToneMap::for_picture(color, luminance);
            let format = if tone_map.is_some() {
                "rgba64le"
            } else {
                "rgba"
            };
            let description = format!(
                "scale={width}:{height}:{}:flags=bilinear+accurate_rnd+full_chroma_int,\
                 format={format}{turn}",
                color.scale_input()
            );
            self.filter = Some(Filter {
                key,
                graph: FilterGraph::new(
                    FilterMedia::Video,
                    &picture_args(frame, self.timebase)?,
                    &description,
                )?,
                tone_map,
            });
        }
        let Some(filter) = &mut self.filter else {
            return Err(MediaError::Unsupported("thumbnail filter".into()));
        };
        filter.graph.push(Some(frame))?;
        if filter.graph.pull(&mut self.scaled)? != Received::Output {
            return Err(MediaError::Unsupported(
                "thumbnail filter produced nothing".into(),
            ));
        }
        match &filter.tone_map {
            Some(tone_map) => tone_map.apply(&self.scaled),
            None => crate::still::rgba_image(&self.scaled),
        }
    }
}

/// The size to scale a `width` × `height` picture with `sample_aspect` pixels to so it shows at
/// its display aspect, no wider than `max_width`. Even, for chroma-subsampled formats.
fn thumbnail_size(
    width: u32,
    height: u32,
    sample_aspect: (i32, i32),
    max_width: u32,
) -> (u32, u32) {
    let (num, den) = sample_aspect;
    let aspect = if num > 0 && den > 0 {
        f64::from(num) / f64::from(den)
    } else {
        1.0
    };
    let display_width = (f64::from(width.max(1)) * aspect).max(1.0);
    let even = |value: f64| ((value / 2.0).round() as u32 * 2).max(2);
    let out_width = even(display_width.min(f64::from(max_width)));
    let out_height = even(f64::from(out_width) * f64::from(height.max(1)) / display_width);
    (out_width, out_height)
}

#[cfg(test)]
mod tests {
    use super::thumbnail_size;

    #[test]
    fn anamorphic_pictures_are_scaled_to_their_display_aspect() {
        // DVD: 720×480 with 32:27 pixels shows at 16:9.
        assert_eq!(thumbnail_size(720, 480, (32, 27), 160), (160, 90));
        assert_eq!(thumbnail_size(320, 180, (0, 1), 160), (160, 90));
        assert_eq!(thumbnail_size(100, 50, (1, 1), 160), (100, 50));
    }
}

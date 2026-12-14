//! The picture a file carries as its cover, such as an MP3's album art.

use std::path::Path;

use crate::ffi::{
    CodecContext, FilterGraph, FilterMedia, Frame, Packet, Received, pixel_format_name,
};
use crate::{Demuxer, MediaError, RgbaImage, StreamDetails};

const MAX_PACKETS: usize = 64;

/// The file's cover art, scaled down to fit a `max_size` square; `None` if it has none.
pub fn cover_art(path: &Path, max_size: u32) -> Result<Option<RgbaImage>, MediaError> {
    let mut demuxer = Demuxer::open(path)?;
    let info = demuxer.info();
    let Some(stream) = info
        .streams
        .iter()
        .find(|s| matches!(&s.details, StreamDetails::Video(video) if video.attached_picture))
        .map(|s| s.index)
    else {
        return Ok(None);
    };
    demuxer.select_streams(&[stream]);
    let mut codec = CodecContext::decoder(&demuxer.stream_params(stream)?, None)?;
    let mut packet = Packet::new()?;
    let mut frame = Frame::new()?;
    // The picture is a single packet, handed out first; a damaged file that lacks it isn't
    // read to the end looking for it.
    for _ in 0..MAX_PACKETS {
        if !demuxer.read(&mut packet)? {
            break;
        }
        if packet.stream_index() != stream {
            continue;
        }
        codec.send_packet(Some(&packet))?;
        codec.send_packet(None)?;
        return match codec.receive_frame(&mut frame)? {
            Received::Output => scale(&frame, max_size).map(Some),
            Received::Again | Received::Eof => Ok(None),
        };
    }
    Ok(None)
}

/// `width` × `height` shrunk to fit a `max_size` square, keeping its shape; never enlarged.
fn fitted_size(width: u32, height: u32, max_size: u32) -> (u32, u32) {
    let (width, height, max_size) = (width.max(1), height.max(1), max_size.max(1));
    if width <= max_size && height <= max_size {
        return (width, height);
    }
    let scale = f64::from(max_size) / f64::from(width.max(height));
    let fit = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (fit(width), fit(height))
}

fn scale(frame: &Frame, max_size: u32) -> Result<RgbaImage, MediaError> {
    let format = pixel_format_name(frame.format())
        .ok_or_else(|| MediaError::Unsupported("cover art pixel format".into()))?;
    let args = format!(
        "video_size={}x{}:pix_fmt={format}:time_base=1/1:pixel_aspect=1/1",
        frame.width(),
        frame.height()
    );
    let (width, height) = fitted_size(frame.width(), frame.height(), max_size);
    let description = format!("scale={width}:{height}:flags=bicubic,format=rgba");
    let mut graph = FilterGraph::new(FilterMedia::Video, &args, &description)?;
    graph.push(Some(frame))?;
    let mut scaled = Frame::new()?;
    if graph.pull(&mut scaled)? != Received::Output {
        return Err(MediaError::Unsupported(
            "cover art filter produced nothing".into(),
        ));
    }
    let (bytes, stride) = scaled
        .plane(0)
        .ok_or_else(|| MediaError::Unsupported("cover art plane".into()))?;
    let row = scaled.width() as usize * 4;
    let pixels = bytes
        .chunks(stride)
        .take(scaled.height() as usize)
        .flat_map(|line| &line[..row.min(line.len())])
        .copied()
        .collect();
    Ok(RgbaImage {
        width: scaled.width(),
        height: scaled.height(),
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::fitted_size;

    #[test]
    fn covers_shrink_to_fit_keeping_their_shape_and_never_grow() {
        assert_eq!(fitted_size(1000, 1000, 500), (500, 500));
        assert_eq!(fitted_size(1200, 600, 300), (300, 150));
        assert_eq!(fitted_size(200, 100, 500), (200, 100));
    }
}

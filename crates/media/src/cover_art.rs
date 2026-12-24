//! The picture a file carries as its cover, such as an MP3's album art.

use std::path::Path;

use cut::Timebase;

use crate::ffi::{
    CodecContext, DecoderThreads, FilterGraph, FilterMedia, Frame, Packet, Received, picture_args,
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
    let mut codec = CodecContext::decoder(&demuxer.stream_params(stream)?, DecoderThreads::One)?;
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
    let (width, height) = fitted_size(frame.width(), frame.height(), max_size);
    let description = format!("scale={width}:{height}:flags=bicubic,format=rgba");
    let mut graph = FilterGraph::new(
        FilterMedia::Video,
        &picture_args(frame, Timebase::MICROS)?,
        &description,
    )?;
    graph.push(Some(frame))?;
    let mut scaled = Frame::new()?;
    if graph.pull(&mut scaled)? != Received::Output {
        return Err(MediaError::Unsupported(
            "cover art filter produced nothing".into(),
        ));
    }
    crate::still::rgba_image(&scaled)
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

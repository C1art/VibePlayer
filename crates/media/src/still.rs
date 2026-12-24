//! Still pictures: snapshots saved as PNG, and the palette a GIF is drawn with.

use cut::Crop;

use crate::ffi::{CodecContext, FilterGraph, FilterMedia, Frame, Packet, Received};
use crate::{MediaError, RgbaImage, Rotation};

/// Every sample is squeezed to this size before its colors are counted: only how often each
/// color appears matters, not where.
const PALETTE_SAMPLE_SIZE: u32 = 192;

/// `image` as the bytes of a PNG file.
pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, MediaError> {
    crate::init();
    let mut codec = CodecContext::open_image_encoder("png", image.width, image.height, "rgba")?;
    let frame = Frame::rgba(image.width, image.height, &image.pixels)?;
    codec.send_frame(Some(&frame))?;
    codec.send_frame(None)?;
    let mut packet = Packet::new()?;
    if codec.receive_packet(&mut packet)? != Received::Output {
        return Err(MediaError::Unsupported(
            "the PNG encoder wrote nothing".into(),
        ));
    }
    Ok(packet.data().to_vec())
}

/// The 256 colors that draw `samples` best, as a 16 × 16 picture for `paletteuse`.
pub fn gif_palette(samples: &[RgbaImage]) -> Result<RgbaImage, MediaError> {
    crate::init();
    let size = PALETTE_SAMPLE_SIZE;
    let args = format!("video_size={size}x{size}:pix_fmt=rgba:time_base=1/25:pixel_aspect=1/1");
    let mut graph = FilterGraph::new(
        FilterMedia::Video,
        &args,
        "palettegen=max_colors=256:stats_mode=full,format=rgba",
    )?;
    for (index, sample) in samples.iter().enumerate() {
        let squeezed = squeeze(sample, size);
        let mut frame = Frame::rgba(size, size, &squeezed)?;
        frame.set_pts(Some(cut::Ticks(index as i64)));
        graph.push(Some(&frame))?;
    }
    graph.push(None)?;
    let mut palette = Frame::new()?;
    if graph.pull(&mut palette)? != Received::Output {
        return Err(MediaError::Unsupported(
            "no colors to build a palette from".into(),
        ));
    }
    rgba_image(&palette)
}

impl RgbaImage {
    /// The picture turned clockwise by `rotation`.
    pub fn turned(&self, rotation: Rotation) -> RgbaImage {
        let (width, height) = (self.width, self.height);
        let (new_width, new_height) = if rotation.is_sideways() {
            (height, width)
        } else {
            (width, height)
        };
        let mut pixels = Vec::with_capacity(self.pixels.len());
        for y in 0..new_height {
            for x in 0..new_width {
                // Where this output pixel comes from in the picture as it was.
                let (from_x, from_y) = match rotation {
                    Rotation::None => (x, y),
                    Rotation::Clockwise90 => (y, height - 1 - x),
                    Rotation::Half => (width - 1 - x, height - 1 - y),
                    Rotation::Clockwise270 => (width - 1 - y, x),
                };
                let at = ((from_y * width + from_x) * 4) as usize;
                pixels.extend_from_slice(self.pixels.get(at..at + 4).unwrap_or(&[0, 0, 0, 255]));
            }
        }
        RgbaImage {
            width: new_width,
            height: new_height,
            pixels,
        }
    }

    /// The part of the picture inside `crop`, clamped to the picture.
    pub fn cropped(&self, crop: Crop) -> RgbaImage {
        let x = crop.x.min(self.width.saturating_sub(1));
        let y = crop.y.min(self.height.saturating_sub(1));
        let width = crop.width.clamp(1, self.width - x);
        let height = crop.height.clamp(1, self.height - y);
        let row = self.width as usize * 4;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for line in y..y + height {
            let start = line as usize * row + x as usize * 4;
            pixels.extend_from_slice(&self.pixels[start..start + width as usize * 4]);
        }
        RgbaImage {
            width,
            height,
            pixels,
        }
    }
}

/// `image` resampled to `size` × `size` by nearest neighbour.
fn squeeze(image: &RgbaImage, size: u32) -> Vec<u8> {
    let (width, height) = (image.width.max(1), image.height.max(1));
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        let source_y = (y * height / size).min(height - 1);
        for x in 0..size {
            let source_x = (x * width / size).min(width - 1);
            let at = ((source_y * width + source_x) * 4) as usize;
            pixels.extend_from_slice(image.pixels.get(at..at + 4).unwrap_or(&[0, 0, 0, 255]));
        }
    }
    pixels
}

/// A packed RGBA frame copied out with tightly packed rows.
pub(crate) fn rgba_image(frame: &Frame) -> Result<RgbaImage, MediaError> {
    let (width, height) = (frame.width(), frame.height());
    let (bytes, stride) = frame
        .plane(0)
        .ok_or_else(|| MediaError::Unsupported("picture without a plane".into()))?;
    let row = width as usize * 4;
    let mut pixels = Vec::with_capacity(row * height as usize);
    for line in bytes.chunks(stride.max(1)).take(height as usize) {
        pixels.extend_from_slice(&line[..row.min(line.len())]);
    }
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, color: [u8; 4]) -> RgbaImage {
        RgbaImage {
            width,
            height,
            pixels: color.repeat((width * height) as usize),
        }
    }

    #[test]
    fn a_quarter_turn_moves_the_top_left_corner_to_the_top_right() {
        let mut image = solid(3, 2, [0, 0, 0, 255]);
        image.pixels[..4].copy_from_slice(&[255, 255, 255, 255]);
        let turned = image.turned(Rotation::Clockwise90);
        assert_eq!((turned.width, turned.height), (2, 3));
        assert_eq!(&turned.pixels[4..8], &[255, 255, 255, 255]);
        assert_eq!(turned.turned(Rotation::Clockwise270), image);
    }

    #[test]
    fn a_snapshot_encodes_as_a_png_file() {
        let png = encode_png(&solid(4, 2, [200, 10, 10, 255])).expect("png");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn a_palette_holds_the_colors_of_its_samples() {
        let red = solid(8, 8, [255, 0, 0, 255]);
        let blue = solid(4, 6, [0, 0, 255, 255]);
        let palette = gif_palette(&[red, blue]).expect("palette");
        assert_eq!((palette.width, palette.height), (16, 16));
        let colors: Vec<&[u8]> = palette.pixels.chunks(4).collect();
        assert!(colors.contains(&&[255, 0, 0, 255][..]));
        assert!(colors.contains(&&[0, 0, 255, 255][..]));
    }
}

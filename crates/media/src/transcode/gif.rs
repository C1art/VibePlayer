//! Drawing pictures with a GIF's 256 colors.

use cut::Ticks;

use crate::ffi::{FilterGraph, Frame, Received, picture_args};
use crate::tone_map::ToneMap;
use crate::{ColorInfo, MediaError, RgbaImage};

/// How a GIF is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GifStyle {
    /// `None` keeps the source's timing.
    pub frame_rate: Option<u32>,
    /// From [`crate::gif_palette`].
    pub palette: RgbaImage,
}

/// Maps RGBA pictures of one size to the palette.
pub(super) struct GifPainter {
    style: GifStyle,
    graph: Option<FilterGraph>,
    /// For the pictures coming in now, when they are HDR or wide gamut.
    tone_map: Option<ToneMap>,
    painted: Frame,
}

impl GifPainter {
    pub fn new(style: GifStyle) -> Result<GifPainter, MediaError> {
        Ok(GifPainter {
            style,
            graph: None,
            tone_map: None,
            painted: Frame::new()?,
        })
    }

    /// Prepares for other pictures and returns the filters that turn them into what
    /// [`GifPainter::paint`] takes.
    pub fn expect(&mut self, color: ColorInfo, tone_map: Option<ToneMap>) -> String {
        let format = if tone_map.is_some() {
            "rgba64le"
        } else {
            "rgba"
        };
        self.tone_map = tone_map;
        let rate = match self.style.frame_rate {
            Some(rate) => format!("fps={},", rate.max(1)),
            None => String::new(),
        };
        format!(
            "{rate}scale={}:flags=bicubic+accurate_rnd+full_chroma_int,format={format}",
            color.scale_input()
        )
    }

    /// The picture in the palette's colors, stamped like `picture`.
    pub fn paint(&mut self, picture: &Frame) -> Result<&Frame, MediaError> {
        let mapped;
        let picture = match &self.tone_map {
            Some(tone_map) => {
                let image = tone_map.apply(picture)?;
                let mut frame = Frame::rgba(image.width, image.height, &image.pixels)?;
                frame.set_pts(picture.pts());
                mapped = frame;
                &mapped
            }
            None => picture,
        };
        let graph = match &mut self.graph {
            Some(graph) => graph,
            None => self
                .graph
                .insert(palette_graph(picture, &self.style.palette)?),
        };
        graph.push(Some(picture))?;
        if graph.pull(&mut self.painted)? != Received::Output {
            return Err(MediaError::Unsupported("the GIF's colors".into()));
        }
        Ok(&self.painted)
    }
}

fn palette_graph(picture: &Frame, palette: &RgbaImage) -> Result<FilterGraph, MediaError> {
    // Pictures are painted one at a time, so their real timebase doesn't matter.
    let timebase = cut::Timebase::MICROS;
    let mut palette = Frame::rgba(palette.width, palette.height, &palette.pixels)?;
    palette.set_pts(Some(Ticks::ZERO));
    let mut graph = FilterGraph::with_side_input(
        &picture_args(picture, timebase)?,
        &picture_args(&palette, timebase)?,
        "[in][side]paletteuse=dither=sierra2_4a",
    )?;
    graph.push_side(Some(&palette))?;
    graph.push_side(None)?;
    Ok(graph)
}

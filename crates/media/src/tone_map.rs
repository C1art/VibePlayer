//! HDR and wide-gamut pictures as ordinary sRGB ones, for stills and GIFs. The same math as the
//! player's shader (`render/shaders/video.wgsl`), so they look like the video does on an SDR
//! screen.

use crate::ffi::{Frame, MasteringLuminance};
use crate::{ColorInfo, MediaError, RgbaImage, Transfer};

/// Brightness of SDR white in nits, per ITU-R BT.2408.
pub const SDR_WHITE_NITS: f32 = 203.0;
/// How bright HDR gets at most when the file doesn't say.
pub const DEFAULT_HDR_PEAK_NITS: f32 = 1000.0;

/// Samples are looked up by their top 12 bits; no video carries more.
const TABLE_BITS: u32 = 12;

/// Converts pictures of one kind, handed over as `rgba64le`.
pub(crate) struct ToneMap {
    transfer: Transfer,
    /// To BT.709 primaries, as rows.
    gamut: [[f32; 3]; 3],
    /// The brightest the picture gets, with SDR white as 1.
    peak: f32,
    /// Encoded sample to light: with SDR white as 1, or scene light for HLG.
    light: Vec<f32>,
}

impl ToneMap {
    /// `None` for pictures that can be shown as they are.
    pub fn for_picture(color: ColorInfo, luminance: MasteringLuminance) -> Option<ToneMap> {
        let gamut = color.primaries.to_bt709();
        if gamut.is_none() && !color.is_hdr() {
            return None;
        }
        let peak = luminance
            .max_content
            .or(luminance.max_mastering)
            .unwrap_or(DEFAULT_HDR_PEAK_NITS);
        let last = (1u32 << TABLE_BITS) - 1;
        Some(ToneMap {
            transfer: color.transfer,
            gamut: gamut.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
            peak: (peak / SDR_WHITE_NITS).max(1.0),
            light: (0..=last)
                .map(|code| light(color.transfer, code as f32 / last as f32))
                .collect(),
        })
    }

    /// An `rgba64le` frame as a picture for an SDR screen.
    pub fn apply(&self, frame: &Frame) -> Result<RgbaImage, MediaError> {
        let (width, height) = (frame.width(), frame.height());
        let (bytes, stride) = frame
            .plane(0)
            .ok_or_else(|| MediaError::Unsupported("picture without a plane".into()))?;
        let row = width as usize * 8;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for line in bytes.chunks(stride.max(1)).take(height as usize) {
            for pixel in line[..row.min(line.len())].as_chunks::<8>().0 {
                let sample = |at: usize| {
                    let code = u16::from_le_bytes([pixel[at], pixel[at + 1]]);
                    self.light[usize::from(code >> (16 - TABLE_BITS))]
                };
                let shown = self.shown([sample(0), sample(2), sample(4)]);
                let byte = |value: f32| (value * 255.0 + 0.5) as u8;
                pixels.extend_from_slice(&[
                    byte(shown[0]),
                    byte(shown[1]),
                    byte(shown[2]),
                    pixel[7],
                ]);
            }
        }
        Ok(RgbaImage {
            width,
            height,
            pixels,
        })
    }

    fn shown(&self, mut rgb: [f32; 3]) -> [f32; 3] {
        if self.transfer == Transfer::Hlg {
            // Display OOTF for a 1000-nit reference display, system gamma 1.2.
            let luma = 0.2627 * rgb[0] + 0.6780 * rgb[1] + 0.0593 * rgb[2];
            let scale = 1000.0 / SDR_WHITE_NITS * luma.max(1e-6).powf(0.2);
            rgb = rgb.map(|value| value * scale);
        }
        rgb = self
            .gamut
            .map(|row| (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).max(0.0));
        if matches!(self.transfer, Transfer::Pq | Transfer::Hlg) {
            // Extended Reinhard on luminance: keeps midtones, rolls highlights off to the peak.
            let l = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
            if l <= 0.0 {
                return [0.0; 3];
            }
            let mapped = l * (1.0 + l / (self.peak * self.peak)) / (1.0 + l);
            rgb = rgb.map(|value| value * (mapped / l));
        }
        rgb.map(|value| value.clamp(0.0, 1.0).powf(1.0 / 2.4))
    }
}

/// The light an encoded sample from 0 to 1 stands for.
fn light(transfer: Transfer, encoded: f32) -> f32 {
    match transfer {
        Transfer::Pq => {
            let (m1, m2) = (0.159_301_76, 78.843_75);
            let (c1, c2, c3) = (0.835_937_5, 18.851_563, 18.6875);
            let p = encoded.powf(1.0 / m2);
            let linear = ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1);
            linear * 10_000.0 / SDR_WHITE_NITS
        }
        Transfer::Hlg => {
            let (a, b, c) = (0.178_832_77, 0.284_668_92, 0.559_910_7);
            if encoded <= 0.5 {
                encoded * encoded / 3.0
            } else {
                (((encoded - c) / a).exp() + b) / 12.0
            }
        }
        Transfer::Sdr | Transfer::Linear => encoded.powf(2.4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorRange, Matrix, Primaries};

    fn hdr10() -> ColorInfo {
        ColorInfo {
            matrix: Matrix::Bt2020,
            primaries: Primaries::Bt2020,
            transfer: Transfer::Pq,
            range: ColorRange::Limited,
        }
    }

    #[test]
    fn hdr_white_stays_white_and_the_peak_fills_the_range() {
        let map = ToneMap::for_picture(hdr10(), MasteringLuminance::default()).expect("HDR");
        // PQ codes for 0, 203 (SDR white) and 1000 nits.
        let grey = |code: f32| map.shown([light(Transfer::Pq, code); 3]);
        assert_eq!(grey(0.0), [0.0; 3]);
        let white = grey(0.5807);
        assert!((white[0] - white[2]).abs() < 0.01, "{white:?}");
        assert!((0.7..0.85).contains(&white[1]), "{white:?}");
        assert!(grey(0.7518)[1] > 0.98);
    }

    #[test]
    fn ordinary_pictures_are_left_alone() {
        let sdr = ColorInfo {
            matrix: Matrix::Bt709,
            primaries: Primaries::Bt709,
            transfer: Transfer::Sdr,
            range: ColorRange::Limited,
        };
        assert!(ToneMap::for_picture(sdr, MasteringLuminance::default()).is_none());
    }
}

use serde::{Deserialize, Serialize};

/// The smallest crop side, in pixels; encoders refuse tinier pictures.
pub const MIN_CROP_SIDE: u32 = 16;

/// A rectangle of the upright picture (rotation applied, pixels as stored), in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The shapes a crop can be held to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Aspect {
    #[default]
    Free,
    Wide,
    Tall,
    Square,
}

impl Aspect {
    pub const ALL: [Aspect; 4] = [Aspect::Free, Aspect::Wide, Aspect::Tall, Aspect::Square];

    /// Width over height, or `None` when free.
    pub fn ratio(self) -> Option<f64> {
        match self {
            Aspect::Free => None,
            Aspect::Wide => Some(16.0 / 9.0),
            Aspect::Tall => Some(9.0 / 16.0),
            Aspect::Square => Some(1.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Aspect::Free => "Free",
            Aspect::Wide => "16:9",
            Aspect::Tall => "9:16",
            Aspect::Square => "1:1",
        }
    }
}

impl Crop {
    pub fn full(width: u32, height: u32) -> Crop {
        Crop {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    pub fn is_full(&self, width: u32, height: u32) -> bool {
        *self == Crop::full(width, height).fitted(width, height)
    }

    /// Kept inside a `width`×`height` picture, at least [`MIN_CROP_SIDE`] a side, with even
    /// position and size, as 4:2:0 video needs.
    pub fn fitted(self, width: u32, height: u32) -> Crop {
        let even = |value: u32| value & !1;
        let fit = |start: u32, size: u32, limit: u32| {
            let limit = even(limit).max(2);
            let size = even(size).clamp(MIN_CROP_SIDE.min(limit), limit);
            let start = even(start).min(limit - size);
            (start, size)
        };
        let (x, width) = fit(self.x, self.width, width);
        let (y, height) = fit(self.y, self.height, height);
        Crop {
            x,
            y,
            width,
            height,
        }
    }

    /// The largest rectangle of `aspect` around this one's center that fits the picture; the
    /// same rectangle when free.
    pub fn with_aspect(self, aspect: Aspect, width: u32, height: u32) -> Crop {
        let Some(ratio) = aspect.ratio() else {
            return self.fitted(width, height);
        };
        let center_x = f64::from(self.x) + f64::from(self.width) / 2.0;
        let center_y = f64::from(self.y) + f64::from(self.height) / 2.0;
        let (frame_w, frame_h) = (f64::from(width), f64::from(height));
        let (w, h) = if frame_w / frame_h > ratio {
            (frame_h * ratio, frame_h)
        } else {
            (frame_w, frame_w / ratio)
        };
        let x = (center_x - w / 2.0).clamp(0.0, frame_w - w);
        let y = (center_y - h / 2.0).clamp(0.0, frame_h - h);
        Crop {
            x: x.round() as u32,
            y: y.round() as u32,
            width: w.round() as u32,
            height: h.round() as u32,
        }
        .fitted(width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_are_kept_even_inside_the_picture_and_not_too_small() {
        let crop = Crop {
            x: 1_901,
            y: 7,
            width: 301,
            height: 3,
        }
        .fitted(1920, 1080);
        assert_eq!(
            crop,
            Crop {
                x: 1_620,
                y: 6,
                width: 300,
                height: MIN_CROP_SIDE,
            }
        );
    }

    #[test]
    fn an_aspect_takes_the_largest_rectangle_around_the_center() {
        let full = Crop::full(1920, 1080);
        let tall = full.with_aspect(Aspect::Tall, 1920, 1080);
        assert_eq!(tall.height, 1080);
        assert_eq!(tall.width, 608);
        assert_eq!(tall.x, (1920 - 608) / 2);
        let square = full.with_aspect(Aspect::Square, 1920, 1080);
        assert_eq!((square.width, square.height), (1080, 1080));
        assert!(full.is_full(1920, 1080));
    }
}

/// How a video stream encodes color, as needed to convert it to display RGB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorInfo {
    pub matrix: Matrix,
    pub primaries: Primaries,
    pub transfer: Transfer,
    pub range: ColorRange,
}

impl ColorInfo {
    /// Fills unspecified fields the way most players do: HD and up is BT.709, SD is BT.601,
    /// and YUV without a range flag is limited range.
    pub fn resolved(self, height: u32) -> ColorInfo {
        let default_matrix = if height > 576 {
            Matrix::Bt709
        } else {
            Matrix::Bt601
        };
        let matrix = match self.matrix {
            Matrix::Unspecified => match self.primaries {
                Primaries::Bt2020 => Matrix::Bt2020,
                _ => default_matrix,
            },
            known => known,
        };
        let primaries = match self.primaries {
            Primaries::Unspecified => match matrix {
                Matrix::Bt2020 => Primaries::Bt2020,
                Matrix::Bt601 => Primaries::Bt601,
                _ => Primaries::Bt709,
            },
            known => known,
        };
        let range = match self.range {
            ColorRange::Unspecified if matrix == Matrix::Rgb => ColorRange::Full,
            ColorRange::Unspecified => ColorRange::Limited,
            known => known,
        };
        ColorInfo {
            matrix,
            primaries,
            transfer: self.transfer,
            range,
        }
    }

    /// Options that tell FFmpeg's `scale` filter what the pictures coming in are. Without them
    /// it takes any that don't say for BT.601.
    pub(crate) fn scale_input(self) -> String {
        self.scale_options("in")
    }

    /// Options that tell it what to make.
    pub(crate) fn scale_output(self) -> String {
        self.scale_options("out")
    }

    fn scale_options(self, side: &str) -> String {
        let matrix = match self.matrix {
            Matrix::Rgb => return format!("{side}_range=full"),
            Matrix::Bt601 => "bt601",
            Matrix::Bt2020 => "bt2020",
            Matrix::Bt709 | Matrix::Unspecified => "bt709",
        };
        let range = match self.range {
            ColorRange::Full => "full",
            ColorRange::Limited | ColorRange::Unspecified => "limited",
        };
        format!("{side}_color_matrix={matrix}:{side}_range={range}")
    }

    /// This, with what it leaves open taken from `other`.
    pub(crate) fn or(self, other: ColorInfo) -> ColorInfo {
        ColorInfo {
            matrix: match self.matrix {
                Matrix::Unspecified => other.matrix,
                known => known,
            },
            primaries: match self.primaries {
                Primaries::Unspecified => other.primaries,
                known => known,
            },
            transfer: match self.transfer {
                Transfer::Sdr => other.transfer,
                known => known,
            },
            range: match self.range {
                ColorRange::Unspecified => other.range,
                known => known,
            },
        }
    }

    pub fn is_hdr(&self) -> bool {
        matches!(self.transfer, Transfer::Pq | Transfer::Hlg)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Matrix {
    Bt601,
    Bt709,
    Bt2020,
    Rgb,
    #[default]
    Unspecified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Primaries {
    Bt601,
    Bt709,
    Bt2020,
    DciP3,
    #[default]
    Unspecified,
}

impl Primaries {
    /// Linear RGB in these primaries to linear BT.709/sRGB RGB, as matrix rows; `None` when
    /// nothing needs converting.
    pub fn to_bt709(self) -> Option<[[f32; 3]; 3]> {
        match self {
            Primaries::Bt2020 => Some([
                [1.6605, -0.5876, -0.0728],
                [-0.1246, 1.1329, -0.0083],
                [-0.0182, -0.1006, 1.1187],
            ]),
            Primaries::DciP3 => Some([
                [1.2249, -0.2247, 0.0],
                [-0.0420, 1.0419, 0.0],
                [-0.0197, -0.0786, 1.0979],
            ]),
            Primaries::Bt601 | Primaries::Bt709 | Primaries::Unspecified => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transfer {
    /// Any SDR gamma curve (BT.709, BT.601, sRGB, gamma 2.2); shown as-is.
    #[default]
    Sdr,
    Pq,
    Hlg,
    Linear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorRange {
    Limited,
    Full,
    #[default]
    Unspecified,
}

impl std::fmt::Display for ColorInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let matrix = match self.matrix {
            Matrix::Bt601 => "BT.601",
            Matrix::Bt709 => "BT.709",
            Matrix::Bt2020 => "BT.2020",
            Matrix::Rgb => "RGB",
            Matrix::Unspecified => "unspecified",
        };
        let transfer = match self.transfer {
            Transfer::Sdr => "SDR",
            Transfer::Pq => "HDR10 (PQ)",
            Transfer::Hlg => "HLG",
            Transfer::Linear => "linear",
        };
        let range = match self.range {
            ColorRange::Limited => "limited",
            ColorRange::Full => "full",
            ColorRange::Unspecified => "unspecified",
        };
        write!(f, "{matrix}, {transfer}, {range} range")
    }
}

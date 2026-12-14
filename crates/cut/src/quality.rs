use serde::{Deserialize, Serialize};

/// How hard a full video re-encode (crop, speed) squeezes the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoQuality {
    High,
    #[default]
    Balanced,
    Small,
}

impl VideoQuality {
    pub const ALL: [VideoQuality; 3] = [
        VideoQuality::High,
        VideoQuality::Balanced,
        VideoQuality::Small,
    ];

    pub fn label(self) -> &'static str {
        match self {
            VideoQuality::High => "High",
            VideoQuality::Balanced => "Balanced",
            VideoQuality::Small => "Small file",
        }
    }
}

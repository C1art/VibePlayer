//! What the editor's export makes, as last chosen.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportChoices {
    pub kind: OutputChoice,
    pub container: ContainerChoice,
    pub size: SizeChoice,
    /// For [`SizeChoice::FileSize`].
    pub file_size_mb: u32,
    pub gif_frame_rate: u32,
    /// Pixels on the GIF's longer side.
    pub gif_size: u32,
    pub strip_metadata: bool,
    pub keep_subtitles: bool,
    /// For a file with no video.
    pub audio_format: AudioFormatChoice,
}

impl Default for ExportChoices {
    fn default() -> ExportChoices {
        ExportChoices {
            kind: OutputChoice::Video,
            container: ContainerChoice::Same,
            size: SizeChoice::Original,
            file_size_mb: 25,
            gif_frame_rate: 15,
            gif_size: 480,
            strip_metadata: false,
            keep_subtitles: true,
            audio_format: AudioFormatChoice::Same,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputChoice {
    #[default]
    Video,
    AudioOnly,
    Gif,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerChoice {
    /// The source's own format.
    #[default]
    Same,
    Mp4,
    Mkv,
    Mov,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioFormatChoice {
    /// The source's own codec.
    #[default]
    Same,
    Mp3,
    M4a,
    Flac,
    Wav,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeChoice {
    #[default]
    Original,
    /// Lines on the shorter side.
    Lines(u32),
    FileSize,
}

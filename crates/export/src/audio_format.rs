//! The codec audio comes out in when the user picks a format, and whether that means
//! re-encoding it.

use media::{StreamDetails, StreamInfo};

/// What codec the audio comes out in. Every choice but `Same` is for a file with no video,
/// one track in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioFormat {
    /// Each track keeps its own.
    #[default]
    Same,
    /// At most stereo.
    Mp3,
    /// AAC.
    M4a,
    Flac,
    Wav,
}

/// Codecs a WAV file holds as they are.
const WAV_CODECS: [&str; 8] = [
    "pcm_u8",
    "pcm_s16le",
    "pcm_s24le",
    "pcm_s32le",
    "pcm_f32le",
    "pcm_f64le",
    "pcm_alaw",
    "pcm_mulaw",
];

impl AudioFormat {
    /// The file this format is written to; `None` for the source's own.
    pub fn extension(self) -> Option<&'static str> {
        match self {
            AudioFormat::Same => None,
            AudioFormat::Mp3 => Some("mp3"),
            AudioFormat::M4a => Some("m4a"),
            AudioFormat::Flac => Some("flac"),
            AudioFormat::Wav => Some("wav"),
        }
    }

    /// Whether a track in `codec` comes out in this format without re-encoding.
    pub fn holds(self, codec: &str) -> bool {
        match self {
            AudioFormat::Same => true,
            AudioFormat::Mp3 => codec == "mp3",
            AudioFormat::M4a => codec == "aac",
            AudioFormat::Flac => codec == "flac",
            AudioFormat::Wav => WAV_CODECS.contains(&codec),
        }
    }

    /// The encoder that makes this format from `source`; `None` for the source's own.
    pub fn encoder(self, source: &StreamInfo) -> Option<&'static str> {
        match self {
            AudioFormat::Same => None,
            AudioFormat::Mp3 => Some(media::MP3_ENCODER),
            AudioFormat::M4a => Some("aac"),
            AudioFormat::Flac => Some("flac"),
            // A 24-bit source keeps its depth; anything lossy is CD quality at most.
            AudioFormat::Wav if decodes_to_32_bits(source) => Some("pcm_s24le"),
            AudioFormat::Wav => Some("pcm_s16le"),
        }
    }

    /// The bit rate for a lossy encoder, from the source's: high enough to sound like it.
    pub fn bit_rate(self, source: u64) -> u64 {
        match self {
            AudioFormat::Mp3 => source.clamp(192_000, 320_000),
            AudioFormat::M4a => source.clamp(160_000, 256_000),
            AudioFormat::Same | AudioFormat::Flac | AudioFormat::Wav => source,
        }
    }
}

/// 24-bit FLAC and WAV decode to 32-bit samples.
fn decodes_to_32_bits(source: &StreamInfo) -> bool {
    match &source.details {
        StreamDetails::Audio(audio) => {
            matches!(audio.sample_format.as_deref(), Some("s32" | "s32p"))
        }
        _ => false,
    }
}

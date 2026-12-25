//! Safe FFmpeg wrapper: probe, demux, decode, filter, remux.

mod approach;
mod audio;
mod audio_edits;
mod audio_target;
mod color;
mod cover_art;
mod demux;
mod encode;
mod error;
mod ffi;
mod gpu;
mod info;
mod keyframe_scan;
mod keyframes;
mod loudness;
mod mixer;
mod remux;
mod replay;
mod rotation;
mod sample_convert;
mod seek;
mod still;
mod subtitle;
mod thumbnail;
mod tone_map;
mod transcode;
mod video;
mod video_frame;

pub use audio::{AudioDecoder, AudioEffects, AudioFrame, Decibels, Equalizer, LevelSpan, Speed};
pub use audio_edits::{AudioEdits, Sound, TrackEdit, TrackKeep, TrackOutput};
pub use audio_target::AudioTarget;
pub use color::{ColorInfo, ColorRange, Matrix, Primaries, Transfer};
pub use cover_art::cover_art;
pub use demux::Demuxer;
pub use encode::{MP3_ENCODER, VideoEncoder, can_make_mp3, smart_cut_encoder};
pub use error::MediaError;
pub use ffi::{MasteringLuminance, Packet, StreamParams};
pub use gpu::{GpuPicture, GpuSharing, SharedSurfaces, SlotLease, SurfaceFormat};
pub use info::{AudioInfo, Chapter, MediaInfo, StreamDetails, StreamInfo, VideoInfo};
pub use keyframes::KeyframeSpan;
pub use loudness::{Loudness, LoudnessMeter};
pub use mixer::{AudioMixer, MixedAudio};
pub use remux::{AudioEncoder, Muxer};
pub use rotation::Rotation;
pub use sample_convert::SampleConverter;
pub use still::{encode_png, gif_palette};
pub use subtitle::{Subtitle, SubtitleBitmap, SubtitleContent, SubtitleDecoder};
pub use thumbnail::{RgbaImage, ThumbnailExtractor};
pub use tone_map::{DEFAULT_HDR_PEAK_NITS, SDR_WHITE_NITS};
pub use transcode::{GifStyle, MaxSize, TargetCodec, TranscodeSettings, VideoTranscoder};
pub use video::VideoDecoder;
pub use video_frame::{HardwareDecoding, PlaneLayout, VideoFrame, VideoOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Other,
}

/// One-time FFmpeg setup; safe to call repeatedly.
pub fn init() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(ffi::quiet_logging);
}

/// The FFmpeg build in use, for diagnostics.
pub fn ffmpeg_version() -> String {
    ffi::version()
}

/// Reads a file's streams and metadata.
pub fn probe(path: &std::path::Path) -> Result<MediaInfo, MediaError> {
    Demuxer::open(path).map(|demuxer| demuxer.info())
}

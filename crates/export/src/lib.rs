//! Runs cut plans through `media`: stream copy, smart-cut heads, joining pieces, audio
//! re-encode, verification. Writes to a temporary file, probes it, and only then renames it
//! into place.

mod audio_format;
mod choices;
mod error;
mod gif;
mod job;
mod lead_in;
mod loudness;
mod merge;
mod nal;
mod naming;
mod piece;
mod placement;
mod reencode;
mod remux;
mod sizing;
mod smart;
mod timeline;
mod transcode;
mod verify;

pub use audio_format::AudioFormat;
pub use error::ExportError;
pub use job::{
    AudioSpan, ExportJob, ExportRequest, ExportResult, LoudnessChange, MetadataKeep, OutputKind,
    OutputOptions, PictureHandling, PieceLayout, Progress, Segment, SizeLimit, SubtitleKeep, run,
};
pub use naming::{suggested_output, unique_path};
pub use remux::rewritten_losslessly;
pub use sizing::{MIN_VIDEO_BIT_RATE, video_bit_rate_for};
pub use smart::smart_cut_support;

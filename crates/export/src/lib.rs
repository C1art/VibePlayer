//! Runs cut plans through `media`: stream copy, smart-cut heads, joining pieces, audio
//! re-encode, verification. Writes to a temporary file, probes it, and only then renames it
//! into place.

mod error;
mod job;
mod lead_in;
mod merge;
mod nal;
mod naming;
mod piece;
mod placement;
mod reencode;
mod remux;
mod smart;
mod timeline;
mod transcode;
mod verify;

pub use error::ExportError;
pub use job::{
    AudioSpan, ExportJob, ExportRequest, ExportResult, PieceLayout, Progress, Segment, run,
};
pub use naming::{suggested_output, unique_path};
pub use remux::rewritten_losslessly;
pub use smart::smart_cut_support;

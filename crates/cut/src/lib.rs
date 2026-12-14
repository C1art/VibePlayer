//! Cut planning: in/out points, pieces, keyframe snapping, timestamp rebasing and crop
//! rectangles. Pure logic, no I/O.
//! Also owns the time types every other crate shares.

mod crop;
mod pieces;
mod plan;
mod quality;
pub mod time;

pub use crop::{Aspect, Crop, MIN_CROP_SIDE};
pub use pieces::{Part, Piece, Pieces};
pub use plan::{CutError, CutPlan, ReencodedHead, TrimRequest};
pub use quality::VideoQuality;

pub use time::{ClockPrecision, ClockTime, FrameIndex, SampleRate, StreamIndex, Ticks, Timebase};

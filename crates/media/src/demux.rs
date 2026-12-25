use std::path::{Path, PathBuf};

use cut::{StreamIndex, Ticks, Timebase};

use crate::ffi::{Discard, InputContext, Packet, StreamParams};
use crate::{MediaError, MediaInfo, StreamKind};

/// No picture waits longer than this between being decoded and shown.
const LONGEST_REORDERING: Ticks = Ticks(10_000_000);

/// Reads packets from a file.
pub struct Demuxer {
    input: InputContext,
    path: PathBuf,
    selected: Option<Vec<StreamIndex>>,
}

impl Demuxer {
    pub fn open(path: &Path) -> Result<Demuxer, MediaError> {
        crate::init();
        Ok(Demuxer {
            input: InputContext::open(path)?,
            path: path.to_path_buf(),
            selected: None,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn info(&self) -> MediaInfo {
        MediaInfo::read(&self.path, &self.input)
    }

    pub fn best_stream(&self, kind: StreamKind) -> Option<StreamIndex> {
        self.input.best_stream(kind)
    }

    pub fn timebase(&self, stream: StreamIndex) -> Option<Timebase> {
        self.input.stream(stream)?.timebase()
    }

    /// Only packets of `streams` are read from now on.
    pub fn select_streams(&mut self, streams: &[StreamIndex]) {
        for index in 0..self.input.stream_count() {
            let index = StreamIndex(index);
            let discard = if streams.contains(&index) {
                Discard::Nothing
            } else {
                Discard::Everything
            };
            self.input.set_discard(index, discard);
        }
        self.selected = Some(streams.to_vec());
    }

    /// Reads the next packet of a selected stream into `packet`. Returns `false` at the end of
    /// the file.
    pub fn read(&mut self, packet: &mut Packet) -> Result<bool, MediaError> {
        // Some demuxers (Matroska) ignore the discard flag, so filter here too.
        loop {
            if !self.input.read_packet(packet)? {
                return Ok(false);
            }
            let wanted = self
                .selected
                .as_ref()
                .is_none_or(|streams| streams.contains(&packet.stream_index()));
            if wanted {
                self.repair_timestamps(packet);
                return Ok(true);
            }
        }
    }

    /// Repositions to the last keyframe at or before `target` (microseconds).
    pub fn seek(&mut self, target: Ticks) -> Result<(), MediaError> {
        self.input.seek(None, target)
    }

    /// Whether the format's timestamps can jump partway, as in joined or edited streams.
    pub fn timestamps_may_jump(&self) -> bool {
        self.input.may_jump()
    }

    /// Broadcast formats carry timestamps in the open, where a damaged one can say a packet
    /// shows hours after it is decoded, and everything after it would wait.
    fn repair_timestamps(&self, packet: &mut Packet) {
        if !self.timestamps_may_jump() {
            return;
        }
        let Some((pts, dts)) = packet.pts().zip(packet.dts()) else {
            return;
        };
        let timebase = self
            .timebase(packet.stream_index())
            .unwrap_or(Timebase::MICROS);
        let longest = LONGEST_REORDERING.rescale(Timebase::MICROS, timebase);
        if pts < dts || pts - dts > longest {
            packet.set_timestamps(Some(dts), Some(dts));
        }
    }

    pub(crate) fn input(&self) -> &InputContext {
        &self.input
    }

    pub(crate) fn input_mut(&mut self) -> &mut InputContext {
        &mut self.input
    }

    pub(crate) fn is_selected(&self, stream: StreamIndex) -> bool {
        self.selected
            .as_ref()
            .is_none_or(|streams| streams.contains(&stream))
    }
}

impl Demuxer {
    /// An owned copy of a stream's decoding parameters, for decoders on other threads.
    pub fn stream_params(&self, stream: StreamIndex) -> Result<StreamParams, MediaError> {
        let stream = self
            .input
            .stream(stream)
            .ok_or(MediaError::NoSuchStream(stream))?;
        StreamParams::copy_from(&stream)
    }
}

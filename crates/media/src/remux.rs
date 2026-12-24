use std::collections::BTreeMap;
use std::path::Path;

use cut::{StreamIndex, Ticks, Timebase};

use crate::ffi::{CodecContext, OutputContext, Packet, Received, StreamParams};
use crate::{AudioFrame, AudioTarget, Chapter, Demuxer, MediaError, Rotation, VideoTranscoder};

/// Writes a new file from copied and re-encoded streams.
pub struct Muxer {
    output: OutputContext,
    /// The output streams something was written to, and when each one's last packet is decoded.
    written: BTreeMap<StreamIndex, Option<Ticks>>,
}

impl Muxer {
    /// The container format follows the file extension.
    pub fn create(path: &Path) -> Result<Muxer, MediaError> {
        crate::init();
        Ok(Muxer {
            output: OutputContext::create(path, None)?,
            written: BTreeMap::new(),
        })
    }

    pub fn needs_global_header(&self) -> bool {
        self.output.needs_global_header()
    }

    /// Adds an output stream whose packets are copied unchanged from `source`.
    pub fn add_copied_stream(
        &mut self,
        demuxer: &Demuxer,
        source: StreamIndex,
    ) -> Result<StreamIndex, MediaError> {
        self.output.add_copied_stream(demuxer.input(), source)
    }

    /// Adds an output stream fed by `encoder`, keeping `source`'s language and disposition.
    pub fn add_encoded_stream(
        &mut self,
        encoder: &mut AudioEncoder,
        demuxer: &Demuxer,
        source: StreamIndex,
    ) -> Result<StreamIndex, MediaError> {
        self.output
            .add_encoded_stream(&mut encoder.codec, demuxer.input(), source)
    }

    /// Adds the output stream a whole-video re-encode feeds, keeping `source`'s language and
    /// disposition. The picture is already upright, so no display matrix comes along.
    pub fn add_transcoded_stream(
        &mut self,
        transcoder: &mut VideoTranscoder,
        demuxer: &Demuxer,
        source: StreamIndex,
    ) -> Result<StreamIndex, MediaError> {
        self.output
            .add_encoded_stream(transcoder.codec_mut(), demuxer.input(), source)
    }

    /// Whether the container can carry `source` copied as it is.
    pub fn can_hold(&self, demuxer: &Demuxer, source: StreamIndex) -> bool {
        self.output.can_hold(demuxer.input(), source)
    }

    /// Tags a copied video stream to be shown turned by `rotation`.
    pub fn set_rotation(
        &mut self,
        stream: StreamIndex,
        rotation: Rotation,
    ) -> Result<(), MediaError> {
        self.output
            .set_rotation(stream, rotation.clockwise_degrees())
    }

    /// Drops every tag of an output stream but its language.
    pub fn keep_only_language(&mut self, stream: StreamIndex) -> Result<(), MediaError> {
        self.output.keep_only_language(stream)
    }

    pub fn copy_metadata(&mut self, demuxer: &Demuxer) {
        self.output.copy_metadata_from(demuxer.input());
    }

    pub fn set_chapters(&mut self, chapters: &[Chapter]) -> Result<(), MediaError> {
        self.output.set_chapters(chapters)
    }

    pub fn write_header(&mut self) -> Result<(), MediaError> {
        self.output.write_header()
    }

    /// The timebase packets for `stream` must use; only final after [`Muxer::write_header`].
    pub fn timebase(&self, stream: StreamIndex) -> Option<Timebase> {
        self.output.stream_timebase(stream)
    }

    /// Writes a packet whose stream index and timestamps are already in output terms. One
    /// stamped before the last (damaged files, and some formats just after a seek) moves up to
    /// it: a muxer would refuse the whole file.
    pub fn write(&mut self, packet: &mut Packet) -> Result<(), MediaError> {
        let step = Ticks(i64::from(!self.output.allows_equal_dts()));
        let stream = packet.stream_index();
        let last = self.written.get(&stream).copied().flatten();
        if let (Some(last), Some(dts)) = (last, packet.dts())
            && dts < last + step
        {
            packet.set_timestamps(packet.pts(), Some(last + step));
        }
        if let (Some(pts), Some(dts)) = (packet.pts(), packet.dts())
            && pts < dts
        {
            packet.set_timestamps(Some(dts), Some(dts));
        }
        let dts = packet.dts().or(last);
        if self.output.write_packet(packet)? {
            self.written.insert(stream, dts);
        }
        Ok(())
    }

    /// How many streams have packets. MP4 leaves tracks without any out of the file.
    pub fn streams_with_packets(&self) -> usize {
        self.written.len()
    }

    pub fn finish(self) -> Result<(), MediaError> {
        self.output.finish()
    }
}

/// Re-encodes one audio stream, for exports that change volume or EQ.
pub struct AudioEncoder {
    codec: CodecContext,
}

impl AudioEncoder {
    /// Encodes like `source`, or with the encoder named `codec` when given (e.g. `aac`).
    pub fn open(
        source: &StreamParams,
        codec: Option<&str>,
        bit_rate: u64,
        global_header: bool,
    ) -> Result<AudioEncoder, MediaError> {
        let codec = CodecContext::audio_encoder(&source.view(), codec, bit_rate, global_header)?;
        Ok(AudioEncoder { codec })
    }

    pub fn codec_name(&self) -> String {
        self.codec.codec_name()
    }

    /// The format decoded audio must be converted to before [`AudioEncoder::send`].
    pub fn target(&self) -> AudioTarget {
        AudioTarget {
            sample_format: self
                .codec
                .sample_format_name()
                .unwrap_or_else(|| "fltp".into()),
            sample_rate: self.codec.sample_rate(),
            layout: self.codec.channel_layout_description(),
            frame_size: self.codec.frame_size(),
        }
    }

    pub fn timebase(&self) -> Option<Timebase> {
        self.codec.timebase()
    }

    /// Feeds a frame stamped in the encoder's timebase, or `None` to drain. Returns `false`
    /// when packets must be received first.
    pub fn send(&mut self, frame: Option<&AudioFrame>) -> Result<bool, MediaError> {
        self.codec.send_frame(frame.map(AudioFrame::frame))
    }

    /// The next encoded packet, stamped in the encoder's timebase. `false` when none is ready.
    pub fn receive(&mut self, packet: &mut Packet) -> Result<bool, MediaError> {
        Ok(self.codec.receive_packet(packet)? == Received::Output)
    }
}

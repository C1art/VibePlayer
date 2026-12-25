//! The cut-on video decoded and encoded again, for crop or speed.

use cut::{Crop, StreamIndex, Ticks, Timebase, VideoQuality};
use media::{
    Demuxer, GifStyle, HardwareDecoding, MaxSize, Muxer, Packet, Rotation, Speed, TargetCodec,
    TranscodeSettings, VideoDecoder, VideoOptions, VideoTranscoder,
};

use crate::ExportError;
use crate::placement::Placement;

/// What frames are stamped in on the way through the encoder.
const ENCODER_TIMEBASE: Timebase = Timebase::MPEG;

pub(crate) struct VideoReencode {
    pub index: StreamIndex,
    pub input_timebase: Timebase,
    pub output_timebase: Timebase,
    input: StreamIndex,
    /// Opened for each piece.
    decoder: Option<VideoDecoder>,
    transcoder: VideoTranscoder,
    /// One source frame in microseconds: in pieces faster than normal no more than one frame
    /// is kept per such slot, so the output never runs at a higher rate than the source.
    slot: Option<Ticks>,
    last_slot: Option<i64>,
    last_pts: Option<Ticks>,
}

/// What the re-encoded picture looks like, for the whole file.
#[derive(Clone, Debug)]
pub(crate) struct Look {
    /// The first piece's, which sets the picture size.
    pub crop: Option<Crop>,
    pub turn: Rotation,
    pub max_size: Option<MaxSize>,
    pub quality: VideoQuality,
    pub bit_rate: Option<u64>,
    pub gif: Option<GifStyle>,
}

impl VideoReencode {
    /// `slowest` is the speed of the slowest piece, which sets the frame rate.
    pub fn open(
        demuxer: &Demuxer,
        muxer: &mut Muxer,
        input: StreamIndex,
        extension: &str,
        frame_rate: Option<(i32, i32)>,
        slowest: Speed,
        look: Look,
    ) -> Result<VideoReencode, ExportError> {
        let params = demuxer.stream_params(input)?;
        let input_timebase = params.timebase();
        let rate = match look.gif.as_ref().and_then(|gif| gif.frame_rate) {
            Some(rate) => (i32::try_from(rate).unwrap_or(15).max(1), 1),
            None => output_rate(frame_rate, slowest),
        };
        let settings = TranscodeSettings {
            codec: TargetCodec::for_source(&params, extension),
            quality: look.quality,
            bit_rate: look.bit_rate,
            turn: look.turn,
            max_size: look.max_size,
            gif: look.gif,
            crop: look.crop,
            frame_rate: Some(rate),
            timebase: ENCODER_TIMEBASE,
            global_header: muxer.needs_global_header(),
        };
        let mut transcoder = VideoTranscoder::open(&params, &settings)?;
        let index = muxer.add_transcoded_stream(&mut transcoder, demuxer, input)?;
        let slot = frame_rate.and_then(frame_length);
        Ok(VideoReencode {
            index,
            input_timebase,
            output_timebase: ENCODER_TIMEBASE,
            input,
            decoder: None,
            transcoder,
            slot,
            last_slot: None,
            last_pts: None,
        })
    }

    /// The encoder doing the work, e.g. `hevc_nvenc`.
    pub fn encoder_name(&self) -> &'static str {
        self.transcoder.encoder_name()
    }

    pub fn begin(&mut self, demuxer: &Demuxer, piece: &Placement) -> Result<(), ExportError> {
        self.transcoder.set_crop(piece.crop)?;
        let options = VideoOptions {
            hardware: HardwareDecoding::Auto,
            high_bit_depth: true,
            deinterlace: true,
            gpu: None,
        };
        let mut decoder = VideoDecoder::new(demuxer.stream_params(self.input)?, options)?;
        decoder.aim_at(piece.range().0);
        self.decoder = Some(decoder);
        Ok(())
    }

    /// Decodes a packet (or drains the piece with `None`) and encodes the frames inside it.
    pub fn feed(
        &mut self,
        packet: Option<&Packet>,
        piece: &Placement,
        muxer: &mut Muxer,
    ) -> Result<(), ExportError> {
        let (start, end) = piece.plan.range_in(self.input_timebase);
        let Some(decoder) = &mut self.decoder else {
            return Ok(());
        };
        loop {
            let accepted = decoder.send(packet)?;
            while let Some(mut frame) = decoder.receive()? {
                let source = frame.stream_pts;
                if source < start || source >= end {
                    continue;
                }
                if piece.speed > Speed::NORMAL
                    && let Some(slot) = self.slot
                {
                    let wall = piece.place(source, self.input_timebase, Timebase::MICROS);
                    let number = wall.0.div_euclid(slot.0.max(1));
                    if self.last_slot.is_some_and(|last| number <= last) {
                        continue;
                    }
                    self.last_slot = Some(number);
                }
                let pts = piece.place(source, self.input_timebase, ENCODER_TIMEBASE);
                if self.last_pts.is_some_and(|last| pts <= last) {
                    continue;
                }
                self.last_pts = Some(pts);
                self.transcoder.send(Some((&mut frame, pts)))?;
                write_ready(
                    &mut self.transcoder,
                    self.index,
                    self.output_timebase,
                    muxer,
                )?;
            }
            if accepted {
                return Ok(());
            }
        }
    }

    pub fn end_piece(&mut self, piece: &Placement, muxer: &mut Muxer) -> Result<(), ExportError> {
        self.feed(None, piece, muxer)?;
        self.decoder = None;
        Ok(())
    }

    pub fn finish(&mut self, muxer: &mut Muxer) -> Result<(), ExportError> {
        self.transcoder.send(None)?;
        write_ready(
            &mut self.transcoder,
            self.index,
            self.output_timebase,
            muxer,
        )
    }
}

/// Writes every packet the encoder has ready.
fn write_ready(
    transcoder: &mut VideoTranscoder,
    index: StreamIndex,
    output_timebase: Timebase,
    muxer: &mut Muxer,
) -> Result<(), ExportError> {
    let mut packet = Packet::new()?;
    while transcoder.receive(&mut packet)? {
        let shift = |ticks: Ticks| ticks.rescale(ENCODER_TIMEBASE, output_timebase);
        packet.set_timestamps(packet.pts().map(shift), packet.dts().map(shift));
        packet.set_duration(shift(packet.duration()));
        packet.set_stream_index(index);
        muxer.write(&mut packet)?;
    }
    Ok(())
}

/// The output's frame rate: the source's slowed down, never sped past it (frames are dropped
/// instead). 30 when the source doesn't say.
fn output_rate(source: Option<(i32, i32)>, speed: Speed) -> (i32, i32) {
    let (num, den) = source
        .filter(|(num, den)| *num > 0 && *den > 0)
        .unwrap_or((30, 1));
    if speed < Speed::NORMAL {
        let num = i64::from(num) * i64::from(speed.percent());
        let den = i64::from(den) * 100;
        let divisor = gcd(num, den);
        let fit = |value: i64| i32::try_from(value / divisor).unwrap_or(i32::MAX);
        (fit(num), fit(den))
    } else {
        (num, den)
    }
}

fn frame_length((num, den): (i32, i32)) -> Option<Ticks> {
    (num > 0 && den > 0).then(|| Ticks(1_000_000 * i64::from(den) / i64::from(num)))
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.max(1) } else { gcd(b, a % b) }
}

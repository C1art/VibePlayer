//! One audio track decoded and encoded again, for volume, EQ, or pieces joined into one file.

use cut::{StreamIndex, Ticks, Timebase};
use media::{
    AudioDecoder, AudioEffects, AudioEncoder, AudioFrame, AudioTarget, Decibels, Demuxer, Muxer,
    Packet, SampleConverter, StreamParams,
};

use crate::ExportError;
use crate::placement::{Placement, next_audio_position};

/// The encoder for re-encoded audio: `name`, or one like the source's when `None`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AudioCodec {
    pub name: Option<&'static str>,
    pub bit_rate: u64,
}

impl AudioCodec {
    /// A named encoder must open; otherwise the source's codec, then AAC, are tried.
    pub fn open(
        self,
        params: &StreamParams,
        global_header: bool,
    ) -> Result<AudioEncoder, ExportError> {
        let encoder =
            match self.name {
                Some(name) => AudioEncoder::open(params, Some(name), self.bit_rate, global_header)?,
                None => AudioEncoder::open(params, None, self.bit_rate, global_header).or_else(
                    |_| AudioEncoder::open(params, Some("aac"), self.bit_rate, global_header),
                )?,
            };
        Ok(encoder)
    }
}

pub(crate) struct Reencode {
    pub index: StreamIndex,
    pub input_timebase: Timebase,
    pub output_timebase: Timebase,
    input: StreamIndex,
    /// Opened for each piece, trimmed to it.
    decoder: Option<AudioDecoder>,
    decoded: AudioTarget,
    /// For joined pieces: each piece's last frame is short, and an encoder takes a short
    /// frame only at the very end, so samples are gathered into whole frames across joins.
    converter: Option<SampleConverter>,
    encoder: AudioEncoder,
    sample_rate: i64,
    next_sample: Option<i64>,
    /// Loudness normalization, for the whole track.
    pub gain: Decibels,
}

impl Reencode {
    /// Opens the encoder `codec` names, or else one like the source's (AAC if that can't be
    /// had), and adds its stream.
    pub fn open(
        demuxer: &Demuxer,
        muxer: &mut Muxer,
        input: StreamIndex,
        input_timebase: Timebase,
        codec: AudioCodec,
        joined: bool,
    ) -> Result<Reencode, ExportError> {
        let params = demuxer.stream_params(input)?;
        let mut encoder = codec.open(&params, muxer.needs_global_header())?;
        let index = muxer.add_encoded_stream(&mut encoder, demuxer, input)?;
        let target = encoder.target();
        let (decoded, converter) = if joined {
            let interleaved = AudioTarget {
                sample_format: "flt".into(),
                frame_size: None,
                ..target.clone()
            };
            (interleaved, Some(SampleConverter::new(&target)?))
        } else {
            (target, None)
        };
        Ok(Reencode {
            index,
            input_timebase,
            output_timebase: input_timebase,
            input,
            decoder: None,
            decoded,
            converter,
            sample_rate: i64::from(encoder.target().sample_rate.max(1)),
            encoder,
            next_sample: None,
            gain: Decibels(0),
        })
    }

    /// Starts decoding a new piece, trimmed to its range.
    pub fn begin(&mut self, demuxer: &Demuxer, piece: &Placement) -> Result<(), ExportError> {
        let effects = AudioEffects {
            trim: Some(piece.range()),
            speed: piece.speed,
            gain: self.gain,
            ..AudioEffects::default()
        };
        let params = demuxer.stream_params(self.input)?;
        let mut decoder = AudioDecoder::new(params, self.decoded.clone(), effects)?;
        decoder.set_levels(piece.levels_of(self.input));
        self.decoder = Some(decoder);
        Ok(())
    }

    /// Decodes a packet (or drains the piece with `None`) and encodes what the trim keeps.
    pub fn feed(
        &mut self,
        packet: Option<&Packet>,
        piece: &Placement,
        muxer: &mut Muxer,
    ) -> Result<(), ExportError> {
        let (start, end) = piece.range();
        let rate_timebase = Timebase::new(1, self.sample_rate).unwrap_or(Timebase::MICROS);
        let Some(decoder) = &mut self.decoder else {
            return Ok(());
        };
        loop {
            let accepted = decoder.send(packet)?;
            while let Some(mut frame) = decoder.receive()? {
                let Some(pts) = frame.pts else {
                    continue;
                };
                let samples = frame.sample_count() as i64;
                let frame_end = pts
                    + piece
                        .speed
                        .wall_to_media(Ticks(samples).rescale(rate_timebase, Timebase::MICROS));
                if frame_end <= start || pts >= end {
                    continue;
                }
                let placed = piece.sample_at(pts, self.sample_rate);
                let at = next_audio_position(placed, self.next_sample, self.sample_rate);
                self.next_sample = Some(at + samples);
                match &mut self.converter {
                    Some(converter) => {
                        converter.push(frame.samples(), at)?;
                        while let Some(whole) = converter.pull()? {
                            encode(
                                &mut self.encoder,
                                self.index,
                                self.output_timebase,
                                &whole,
                                muxer,
                            )?;
                        }
                    }
                    None => {
                        frame.set_pts(Ticks(at));
                        encode(
                            &mut self.encoder,
                            self.index,
                            self.output_timebase,
                            &frame,
                            muxer,
                        )?;
                    }
                }
            }
            if accepted {
                return Ok(());
            }
        }
    }

    /// Drains the piece's decoder and closes it.
    pub fn end_piece(&mut self, piece: &Placement, muxer: &mut Muxer) -> Result<(), ExportError> {
        self.feed(None, piece, muxer)?;
        self.decoder = None;
        Ok(())
    }

    pub fn finish(&mut self, muxer: &mut Muxer) -> Result<(), ExportError> {
        if let Some(converter) = &mut self.converter {
            converter.finish()?;
            while let Some(last) = converter.pull()? {
                encode(
                    &mut self.encoder,
                    self.index,
                    self.output_timebase,
                    &last,
                    muxer,
                )?;
            }
        }
        self.encoder.send(None)?;
        drain(&mut self.encoder, self.index, self.output_timebase, muxer)
    }
}

fn encode(
    encoder: &mut AudioEncoder,
    index: StreamIndex,
    output_timebase: Timebase,
    frame: &AudioFrame,
    muxer: &mut Muxer,
) -> Result<(), ExportError> {
    while !encoder.send(Some(frame))? {
        drain(encoder, index, output_timebase, muxer)?;
    }
    drain(encoder, index, output_timebase, muxer)
}

/// Writes every packet the encoder has ready.
pub(crate) fn drain(
    encoder: &mut AudioEncoder,
    index: StreamIndex,
    output_timebase: Timebase,
    muxer: &mut Muxer,
) -> Result<(), ExportError> {
    let encoder_timebase = encoder.timebase().unwrap_or(Timebase::MICROS);
    let mut packet = Packet::new()?;
    while encoder.receive(&mut packet)? {
        let shift = |ticks: Ticks| ticks.rescale(encoder_timebase, output_timebase);
        let (pts, dts) = (packet.pts().map(shift), packet.dts().map(shift));
        packet.set_timestamps(pts, dts);
        packet.set_duration(packet.duration().rescale(encoder_timebase, output_timebase));
        packet.set_stream_index(index);
        muxer.write(&mut packet)?;
    }
    Ok(())
}

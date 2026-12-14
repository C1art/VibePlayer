//! Mixes several audio tracks of the source into one encoded track.

use cut::{SampleRate, StreamIndex, Ticks, Timebase};
use media::{
    AudioDecoder, AudioEdits, AudioEffects, AudioEncoder, AudioMixer, AudioTarget, Demuxer,
    MediaInfo, Muxer, Packet, SampleConverter, Speed, StreamDetails, StreamKind,
};

use crate::ExportError;
use crate::placement::{Placement, next_audio_position};
use crate::reencode::drain;

/// How long the mix waits for a track that is behind in the file before treating its
/// missing part as silence.
const MIX_LAG_LIMIT: Ticks = Ticks(1_000_000);

pub(crate) struct MergedAudio {
    /// The output stream.
    pub index: StreamIndex,
    pub output_timebase: Timebase,
    /// The source streams mixed, by mixer slot.
    inputs: Vec<StreamIndex>,
    /// By mixer slot.
    effects: Vec<AudioEffects>,
    mix_target: AudioTarget,
    /// Opened for each piece, trimmed to it.
    decoders: Vec<AudioDecoder>,
    mixer: AudioMixer,
    converter: SampleConverter,
    encoder: AudioEncoder,
    sample_rate: i64,
    next_sample: Option<i64>,
    /// The current piece's; the mixer lines tracks up by media time.
    speed: Speed,
}

impl MergedAudio {
    /// The audio tracks to mix: those kept, when the edits ask for one track and there are
    /// two or more.
    pub fn inputs(info: &MediaInfo, audio: &AudioEdits) -> Vec<StreamIndex> {
        let kept: Vec<StreamIndex> = info
            .streams_of(StreamKind::Audio)
            .filter(|stream| !audio.get(stream.index).is_removed())
            .map(|stream| stream.index)
            .collect();
        if audio.output == media::TrackOutput::Merged && kept.len() > 1 {
            kept
        } else {
            Vec::new()
        }
    }

    /// Opens the encoder and adds the output stream. The track with the most channels leads:
    /// its codec, layout and language are the mix's.
    pub fn new(
        demuxer: &Demuxer,
        muxer: &mut Muxer,
        info: &MediaInfo,
        inputs: Vec<StreamIndex>,
        audio: &AudioEdits,
        default_bit_rate: u64,
    ) -> Result<MergedAudio, ExportError> {
        let channels = |stream: StreamIndex| match info.stream(stream).map(|s| &s.details) {
            Some(StreamDetails::Audio(audio)) => audio.channels,
            _ => 0,
        };
        // On a tie the first track leads: `max_by_key` keeps the last of equals.
        let lead = inputs
            .iter()
            .rev()
            .copied()
            .max_by_key(|stream| channels(*stream))
            .ok_or_else(|| ExportError::Media(media::MediaError::Unsupported("no audio".into())))?;
        let bit_rate = inputs
            .iter()
            .filter_map(|stream| info.stream(*stream)?.bit_rate)
            .max()
            .unwrap_or(default_bit_rate);
        let params = demuxer.stream_params(lead)?;
        let global_header = muxer.needs_global_header();
        let mut encoder = AudioEncoder::open(&params, None, bit_rate, global_header)
            .or_else(|_| AudioEncoder::open(&params, Some("aac"), bit_rate, global_header))?;
        let target = encoder.target();
        let mix_target = AudioTarget {
            sample_format: "flt".into(),
            sample_rate: target.sample_rate,
            layout: target.layout.clone(),
            frame_size: None,
        };
        let effects = inputs
            .iter()
            .map(|stream| {
                let edit = audio.get(*stream);
                AudioEffects {
                    gain: edit.gain,
                    equalizer: edit.equalizer,
                    ..AudioEffects::default()
                }
            })
            .collect();
        let index = muxer.add_encoded_stream(&mut encoder, demuxer, lead)?;
        Ok(MergedAudio {
            index,
            output_timebase: params.timebase(),
            mixer: AudioMixer::new(
                mix_target.channel_count(),
                SampleRate(target.sample_rate),
                inputs.len(),
            ),
            converter: SampleConverter::new(&target)?,
            sample_rate: i64::from(target.sample_rate.max(1)),
            inputs,
            effects,
            mix_target,
            decoders: Vec::new(),
            encoder,
            next_sample: None,
            speed: Speed::NORMAL,
        })
    }

    pub fn slot(&self, stream: StreamIndex) -> Option<usize> {
        self.inputs.iter().position(|input| *input == stream)
    }

    /// Starts a new piece: each track decoded afresh, trimmed to it, into an empty mix.
    pub fn begin(&mut self, demuxer: &Demuxer, piece: &Placement) -> Result<(), ExportError> {
        self.decoders.clear();
        self.speed = piece.speed;
        for (stream, effects) in self.inputs.iter().zip(&self.effects) {
            let effects = AudioEffects {
                trim: Some(piece.range()),
                speed: piece.speed,
                ..*effects
            };
            let params = demuxer.stream_params(*stream)?;
            self.decoders
                .push(AudioDecoder::new(params, self.mix_target.clone(), effects)?);
        }
        self.mixer = AudioMixer::new(
            self.mix_target.channel_count(),
            SampleRate(self.mix_target.sample_rate),
            self.inputs.len(),
        );
        Ok(())
    }

    /// Decodes a packet of one track into the mix and encodes whatever the mix has ready.
    pub fn feed(
        &mut self,
        slot: usize,
        packet: &Packet,
        piece: &Placement,
        muxer: &mut Muxer,
    ) -> Result<(), ExportError> {
        self.decode(slot, Some(packet))?;
        self.encode_mix(piece, muxer)
    }

    /// Drains every track and the mix.
    pub fn end_piece(&mut self, piece: &Placement, muxer: &mut Muxer) -> Result<(), ExportError> {
        for slot in 0..self.decoders.len() {
            self.decode(slot, None)?;
        }
        self.mixer.finish();
        self.encode_mix(piece, muxer)
    }

    /// Drains the encoder.
    pub fn finish(&mut self, muxer: &mut Muxer) -> Result<(), ExportError> {
        self.converter.finish()?;
        self.encode_converted(muxer)?;
        self.encoder.send(None)?;
        drain(&mut self.encoder, self.index, self.output_timebase, muxer)
    }

    fn decode(&mut self, slot: usize, packet: Option<&Packet>) -> Result<(), ExportError> {
        let Some(decoder) = self.decoders.get_mut(slot) else {
            return Ok(());
        };
        loop {
            let accepted = decoder.send(packet)?;
            while let Some(frame) = decoder.receive()? {
                if let Some(pts) = frame.pts {
                    self.mixer.push(slot, pts, frame.samples(), self.speed);
                }
            }
            if accepted {
                return Ok(());
            }
        }
    }

    /// Places mixed samples on the output timeline.
    fn encode_mix(&mut self, piece: &Placement, muxer: &mut Muxer) -> Result<(), ExportError> {
        let channels = usize::from(self.mixer_channels()).max(1);
        while let Some(mixed) = self.mixer.pop(MIX_LAG_LIMIT) {
            let placed = piece.sample_at(mixed.pts, self.sample_rate);
            let at = next_audio_position(placed, self.next_sample, self.sample_rate);
            self.converter.push(&mixed.samples, at)?;
            self.next_sample = Some(at + (mixed.samples.len() / channels) as i64);
            self.encode_converted(muxer)?;
        }
        Ok(())
    }

    fn mixer_channels(&self) -> u16 {
        self.encoder.target().channel_count()
    }

    fn encode_converted(&mut self, muxer: &mut Muxer) -> Result<(), ExportError> {
        while let Some(frame) = self.converter.pull()? {
            while !self.encoder.send(Some(&frame))? {
                drain(&mut self.encoder, self.index, self.output_timebase, muxer)?;
            }
            drain(&mut self.encoder, self.index, self.output_timebase, muxer)?;
        }
        Ok(())
    }
}

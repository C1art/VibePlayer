//! Measures how loud a track is over the kept pieces, before it is normalized.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use cut::{StreamIndex, Timebase};
use media::{AudioDecoder, AudioEffects, AudioTarget, Decibels, Demuxer, LoudnessMeter, Packet};

use crate::ExportError;
use crate::job::Segment;
use crate::placement::Placement;

/// The gain that brings `stream` to a common loudness over `segments`, with their own volume
/// changes heard as they will be.
pub(crate) fn normalizing_gain(
    source: &Path,
    stream: StreamIndex,
    segments: &[Segment],
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Decibels, ExportError> {
    let mut demuxer = Demuxer::open(source)?;
    demuxer.select_streams(&[stream]);
    let params = demuxer.stream_params(stream)?;
    let timebase = params.timebase();
    let target = AudioTarget::playback(params.view().sample_rate().max(1), 2);
    let mut meter = LoudnessMeter::new(&target)?;
    let mut packet = Packet::new()?;
    let pieces = segments.len().max(1) as f32;
    for (number, segment) in segments.iter().enumerate() {
        let piece = Placement {
            plan: &segment.plan,
            offset: cut::Ticks::ZERO,
            speed: media::Speed::NORMAL,
            crop: None,
            levels: &segment.levels,
        };
        let (start, end) = piece.range();
        let effects = AudioEffects {
            trim: Some((start, end)),
            ..AudioEffects::default()
        };
        let mut decoder =
            AudioDecoder::new(demuxer.stream_params(stream)?, target.clone(), effects)?;
        decoder.set_levels(piece.levels_of(stream));
        let start_in_stream = start.rescale(Timebase::MICROS, timebase);
        demuxer.seek_stream(stream, start_in_stream)?;
        let end_in_stream = end.rescale(Timebase::MICROS, timebase);
        let mut reading = true;
        while reading {
            if cancel.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            reading =
                demuxer.read(&mut packet)? && packet.pts().is_none_or(|pts| pts < end_in_stream);
            if let Some(pts) = packet.pts() {
                let length = (end_in_stream - start_in_stream).0.max(1) as f32;
                let fraction = (pts - start_in_stream).0 as f32 / length;
                progress((number as f32 + fraction.clamp(0.0, 1.0)) / pieces);
            }
            let fed = if reading { Some(&packet) } else { None };
            while !decoder.send(fed)? {
                drain(&mut decoder, &mut meter)?;
            }
            drain(&mut decoder, &mut meter)?;
        }
    }
    Ok(meter.finish()?.normalizing_gain())
}

fn drain(decoder: &mut AudioDecoder, meter: &mut LoudnessMeter) -> Result<(), ExportError> {
    while let Some(frame) = decoder.receive()? {
        meter.push(&frame)?;
    }
    Ok(())
}

//! Reads one kept piece of the source and writes it at its place in the output.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use cut::{CutPlan, StreamIndex, Ticks, Timebase};
use media::{Demuxer, Muxer, Packet, StreamKind};

use crate::ExportError;
use crate::lead_in::{self, SubtitleOutput};
use crate::merge::MergedAudio;
use crate::placement::Placement;
use crate::remux::{Output, is_attached_picture};
use crate::smart::SmartHead;

/// Audio packets this close outside the range are still decoded, then trimmed by sample time.
const AUDIO_DECODE_SLACK: Ticks = Ticks(1_000_000);

/// The cut-on stream, when it is copied. Its decode times must keep rising across joins.
///
/// A piece keeps the frames shown after its end that are decoded before it, since frames inside
/// it may refer to them. When another piece follows, those frames are squeezed into the last
/// moment before the join, so they are decoded but never seen.
pub(crate) struct PrimaryTrack {
    pub index: StreamIndex,
    input_timebase: Timebase,
    output_timebase: Timebase,
    last_dts: Option<Ticks>,
    /// Where the current piece ends in the output timebase, when another piece follows.
    join: Option<Ticks>,
    /// The piece's packets from its first frame past the join on, in decode order.
    tail: Vec<Packet>,
    /// Where the last frame written ends, in the output timebase.
    end: Ticks,
    /// One frame in the output timebase, for packets that don't say how long they are.
    frame: Ticks,
}

impl PrimaryTrack {
    pub fn new(
        index: StreamIndex,
        input_timebase: Timebase,
        output_timebase: Timebase,
        frame: Ticks,
    ) -> PrimaryTrack {
        PrimaryTrack {
            index,
            input_timebase,
            output_timebase,
            last_dts: None,
            join: None,
            tail: Vec::new(),
            end: Ticks::ZERO,
            frame: frame
                .rescale(Timebase::MICROS, output_timebase)
                .max(Ticks(1)),
        }
    }

    /// Starts a piece; `join` is where it ends on the output timeline if another follows.
    fn begin(&mut self, piece: &Placement, followed: bool) {
        self.join = followed
            .then(|| piece.place(piece.plan.end, self.input_timebase, self.output_timebase));
    }

    /// Writes a packet already placed on the output timeline.
    fn write(&mut self, packet: &mut Packet, muxer: &mut Muxer) -> Result<(), ExportError> {
        if let Some(join) = self.join
            && (!self.tail.is_empty() || packet.pts().is_some_and(|pts| pts >= join))
        {
            self.tail.push(packet.try_clone()?);
            return Ok(());
        }
        self.write_now(packet, muxer)
    }

    /// Writes the held tail, its frames past the join shown for a tick each just before it.
    fn end_piece(&mut self, muxer: &mut Muxer) -> Result<(), ExportError> {
        let Some(join) = self.join.take() else {
            return Ok(());
        };
        let mut past: Vec<Ticks> = self
            .tail
            .iter()
            .filter_map(Packet::pts)
            .filter(|pts| *pts >= join)
            .collect();
        past.sort();
        let count = past.len() as i64;
        for mut packet in std::mem::take(&mut self.tail) {
            if let Some(rank) = packet.pts().and_then(|pts| past.binary_search(&pts).ok()) {
                let squeezed = join - Ticks(count - rank as i64);
                let pts = squeezed.max(packet.dts().unwrap_or(squeezed));
                packet.set_timestamps(Some(pts), packet.dts());
                packet.set_duration(Ticks(1));
            }
            self.write_now(&mut packet, muxer)?;
        }
        Ok(())
    }

    fn write_now(&mut self, packet: &mut Packet, muxer: &mut Muxer) -> Result<(), ExportError> {
        // A piece's first keyframe is decoded a little before it shows, which can fall before
        // the previous piece's last packet; it is shown after it, so a later decode time works.
        // Packets without a decode time (some just after a seek) get one, or the muxer would
        // guess one from the start of the file.
        if let Some(last) = self.last_dts
            && packet.dts().is_none_or(|dts| dts <= last)
        {
            packet.set_timestamps(packet.pts(), Some(last + Ticks(1)));
        }
        self.last_dts = packet.dts().or(self.last_dts);
        if let Some(pts) = packet.pts() {
            let duration = Some(packet.duration())
                .filter(|duration| *duration > Ticks::ZERO)
                .unwrap_or(self.frame);
            self.end = self.end.max(pts + duration);
        }
        muxer.write(packet)?;
        Ok(())
    }

    /// The earliest microsecond at or after `planned` that starts after the last frame.
    fn next_start(&self, planned: Ticks) -> Ticks {
        let tick = Ticks(1)
            .rescale(self.output_timebase, Timebase::MICROS)
            .max(Ticks(1));
        let mut start = planned;
        while start.rescale(Timebase::MICROS, self.output_timebase) < self.end {
            start = start + tick;
        }
        start
    }
}

pub(crate) struct Writer<'a> {
    source: &'a Path,
    demuxer: Demuxer,
    muxer: Muxer,
    outputs: Vec<Option<Output>>,
    merged: Option<MergedAudio>,
    subtitles: Vec<SubtitleOutput>,
    primary: Option<PrimaryTrack>,
    is_subtitle: Vec<bool>,
    /// Streams reading must get past before a piece is done.
    needs_finish: Vec<bool>,
    reencoded_frames: usize,
    cancel: &'a AtomicBool,
    /// Audio tracks moved against the picture by `audio_shift` (microseconds), with their
    /// timebases.
    shifted: Vec<Option<Timebase>>,
    audio_shift: Ticks,
}

impl<'a> Writer<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: &'a Path,
        demuxer: Demuxer,
        muxer: Muxer,
        outputs: Vec<Option<Output>>,
        merged: Option<MergedAudio>,
        subtitles: Vec<SubtitleOutput>,
        primary: Option<PrimaryTrack>,
        cancel: &'a AtomicBool,
    ) -> Writer<'a> {
        let info = demuxer.info();
        let is_subtitle = info
            .streams
            .iter()
            .map(|stream| stream.kind == StreamKind::Subtitle)
            .collect();
        let needs_finish = info
            .streams
            .iter()
            .zip(&outputs)
            .map(|(stream, output)| {
                output.is_some()
                    && matches!(stream.kind, StreamKind::Video | StreamKind::Audio)
                    && !is_attached_picture(stream)
            })
            .collect();
        Writer {
            source,
            demuxer,
            muxer,
            outputs,
            merged,
            subtitles,
            primary,
            is_subtitle,
            needs_finish,
            reencoded_frames: 0,
            cancel,
            shifted: Vec::new(),
            audio_shift: Ticks::ZERO,
        }
    }

    /// Moves every audio track but the cut-on one later by `shift` (earlier when negative).
    /// Shifted tracks must be re-encoded: their packets are restamped before decoding.
    pub fn set_audio_shift(&mut self, shift: Ticks, cut_on: StreamIndex) {
        self.audio_shift = shift;
        self.shifted = self
            .demuxer
            .info()
            .streams
            .iter()
            .map(|stream| {
                (stream.kind == StreamKind::Audio && stream.index != cut_on)
                    .then_some(stream.timebase)
                    .flatten()
            })
            .collect();
    }

    pub fn select_streams(&mut self, streams: &[StreamIndex]) {
        self.demuxer.select_streams(streams);
    }

    pub fn reencoded_frames(&self) -> usize {
        self.reencoded_frames
    }

    /// Where the next piece starts: where this one was planned to end, or after its last
    /// frame if that shows later (frames past the end that frames before it depend on).
    pub fn next_offset(&self, planned: Ticks) -> Ticks {
        self.primary
            .as_ref()
            .map_or(planned, |track| track.next_start(planned))
    }

    /// Writes one piece; `followed` when another piece comes after it.
    pub fn write_piece(
        &mut self,
        piece: &Placement,
        followed: bool,
        progress: &dyn Fn(f32),
    ) -> Result<(), ExportError> {
        let plan = piece.plan;
        let Writer {
            source,
            demuxer,
            muxer,
            outputs,
            merged,
            subtitles,
            primary,
            is_subtitle,
            needs_finish,
            reencoded_frames,
            cancel,
            shifted,
            audio_shift,
        } = self;
        for output in outputs.iter_mut().flatten() {
            match output {
                Output::Encode(reencode) => reencode.begin(demuxer, piece)?,
                Output::Transcode(transcode) => transcode.begin(demuxer, piece)?,
                _ => {}
            }
        }
        if let Some(mix) = merged.as_mut() {
            mix.begin(demuxer, piece)?;
        }
        if let Some(track) = primary.as_mut() {
            track.begin(piece, followed);
        }
        // A re-encoded video needs no smart-cut head: it is all re-encoded.
        let mut head = match plan.reencode {
            Some(reencoded) if primary.is_some() => {
                Some(SmartHead::new(demuxer, plan, reencoded.until)?)
            }
            _ => None,
        };
        lead_in::write_cues_on_screen(source, piece, subtitles, muxer)?;
        let decode_from = plan.reencode.map_or(plan.start, |head| head.decode_from);
        // Audio moved later comes from before the picture's start.
        let lead = (*audio_shift)
            .max(Ticks::ZERO)
            .rescale(Timebase::MICROS, plan.timebase);
        demuxer.seek_stream(plan.stream, decode_from - lead)?;
        // The seek can land on an earlier keyframe (formats that seek by decode time);
        // everything of the primary stream before the planned one is left out.
        let mut reached_start = false;
        let mut finished = vec![false; outputs.len()];
        let mut packet = Packet::new()?;
        while demuxer.read(&mut packet)? {
            if cancel.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            let input_index = packet.stream_index();
            let Some(Some(output)) = outputs.get_mut(input_index.0) else {
                continue;
            };
            if let Some(Some(timebase)) = shifted.get(input_index.0) {
                let shift = audio_shift.rescale(Timebase::MICROS, *timebase);
                let (pts, dts) = (packet.pts(), packet.dts());
                packet.set_timestamps(pts.map(|pts| pts + shift), dts.map(|dts| dts + shift));
            }
            match output {
                Output::Copy {
                    index,
                    input_timebase,
                    output_timebase,
                } => {
                    let (timebase, out_index, out_timebase) =
                        (*input_timebase, *index, *output_timebase);
                    let Some(pts) = packet.pts() else {
                        continue;
                    };
                    let dts = packet.dts();
                    if dts.unwrap_or(pts) >= Ticks::ZERO
                        && plan.is_past_end(dts.unwrap_or(pts), timebase)
                    {
                        finished[input_index.0] = true;
                    }
                    if input_index == plan.stream {
                        if !reached_start {
                            if !(packet.is_keyframe() && pts >= decode_from) {
                                continue;
                            }
                            reached_start = true;
                        }
                        if let Some(fraction) = fraction_done(plan, pts) {
                            progress(fraction);
                        }
                        if let Some(active) = &mut head {
                            active.feed(&packet, plan)?;
                            if active.is_finished()
                                && let Some(done) = head.take()
                            {
                                *reencoded_frames += write_head(done, piece, primary, muxer)?;
                            }
                            continue;
                        }
                        if plan.keeps_primary(pts, dts)
                            && let Some(track) = primary.as_mut()
                        {
                            piece.restamp(&mut packet, timebase, out_timebase, out_index);
                            track.write(&mut packet, muxer)?;
                        }
                    } else if plan.keeps_other(pts, timebase) {
                        if is_subtitle[input_index.0] {
                            // A cue running past the end stops there, as the clip does.
                            let end = plan.range_in(timebase).1;
                            if packet.duration() > Ticks::ZERO && pts + packet.duration() > end {
                                packet.set_duration(end - pts);
                            }
                        }
                        piece.restamp(&mut packet, timebase, out_timebase, out_index);
                        muxer.write(&mut packet)?;
                    }
                }
                Output::Picture { index, written } => {
                    if !*written {
                        *written = true;
                        packet.set_timestamps(Some(Ticks::ZERO), Some(Ticks::ZERO));
                        packet.set_duration(Ticks::ZERO);
                        packet.set_stream_index(*index);
                        packet.clear_position();
                        muxer.write(&mut packet)?;
                    }
                }
                Output::Encode(reencode) => {
                    let timebase = reencode.input_timebase;
                    let Some(pts) = packet.pts() else {
                        continue;
                    };
                    if plan.is_past_end(pts, timebase) {
                        finished[input_index.0] = true;
                    }
                    if input_index == plan.stream
                        && let Some(fraction) =
                            fraction_done(plan, pts.rescale(timebase, plan.timebase))
                    {
                        progress(fraction);
                    }
                    if near_cut(plan, pts, timebase) {
                        reencode.feed(Some(&packet), piece, muxer)?;
                    }
                }
                Output::Transcode(transcode) => {
                    let timebase = transcode.input_timebase;
                    let Some(pts) = packet.pts() else {
                        continue;
                    };
                    if plan.is_past_end(packet.dts().unwrap_or(pts), timebase) {
                        finished[input_index.0] = true;
                    }
                    if let Some(fraction) = fraction_done(plan, pts) {
                        progress(fraction);
                    }
                    transcode.feed(Some(&packet), piece, muxer)?;
                }
                Output::Merged {
                    slot,
                    input_timebase,
                } => {
                    let Some(pts) = packet.pts() else {
                        continue;
                    };
                    if plan.is_past_end(pts, *input_timebase) {
                        finished[input_index.0] = true;
                    }
                    if near_cut(plan, pts, *input_timebase)
                        && let Some(mix) = merged.as_mut()
                    {
                        mix.feed(*slot, &packet, piece, muxer)?;
                    }
                }
            }
            let all_done = finished
                .iter()
                .zip(needs_finish.iter())
                .all(|(done, needed)| *done || !needed);
            if all_done {
                break;
            }
        }
        if let Some(mut unfinished) = head.take() {
            unfinished.finish()?;
            *reencoded_frames += write_head(unfinished, piece, primary, muxer)?;
        }
        if let Some(track) = primary.as_mut() {
            track.end_piece(muxer)?;
        }
        for output in outputs.iter_mut().flatten() {
            match output {
                Output::Encode(reencode) => reencode.end_piece(piece, muxer)?,
                Output::Transcode(transcode) => transcode.end_piece(piece, muxer)?,
                _ => {}
            }
        }
        if let Some(mix) = merged.as_mut() {
            mix.end_piece(piece, muxer)?;
        }
        Ok(())
    }

    /// Drains the encoders and hands back the muxer to finish the file.
    pub fn finish(mut self) -> Result<Muxer, ExportError> {
        for output in self.outputs.iter_mut().flatten() {
            match output {
                Output::Encode(reencode) => reencode.finish(&mut self.muxer)?,
                Output::Transcode(transcode) => transcode.finish(&mut self.muxer)?,
                _ => {}
            }
        }
        if let Some(mix) = &mut self.merged {
            mix.finish(&mut self.muxer)?;
        }
        Ok(self.muxer)
    }
}

fn write_head(
    head: SmartHead,
    piece: &Placement,
    primary: &mut Option<PrimaryTrack>,
    muxer: &mut Muxer,
) -> Result<usize, ExportError> {
    let Some(track) = primary.as_mut() else {
        return Ok(0);
    };
    let (input, output, index) = (track.input_timebase, track.output_timebase, track.index);
    head.write(|packet| {
        piece.restamp(packet, input, output, index);
        track.write(packet, muxer)
    })
}

/// Whether audio at `pts` is close enough to the cut to be decoded; samples are then trimmed
/// to the exact range.
fn near_cut(plan: &CutPlan, pts: Ticks, timebase: Timebase) -> bool {
    let (start, end) = plan.range_in(timebase);
    let slack = AUDIO_DECODE_SLACK.rescale(Timebase::MICROS, timebase);
    pts >= start - slack && pts < end + slack
}

fn fraction_done(plan: &CutPlan, pts: Ticks) -> Option<f32> {
    let total = plan.duration().0;
    (total > 0).then(|| ((pts - plan.start).0 as f32 / total as f32).clamp(0.0, 1.0))
}

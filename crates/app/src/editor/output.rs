//! What the export makes: the choices in the export window turned into the export's options
//! and the file's extension.

use std::sync::OnceLock;

use ::export::{AudioFormat, MetadataKeep, OutputKind, OutputOptions, SizeLimit, SubtitleKeep};
use library::{AudioFormatChoice, ContainerChoice, OutputChoice, SizeChoice};

use super::Editor;

/// Whether this FFmpeg can make MP3, looked up once.
fn mp3_encoder_exists() -> bool {
    static EXISTS: OnceLock<bool> = OnceLock::new();
    *EXISTS.get_or_init(media::can_make_mp3)
}

/// Why the export can't be MP3 just now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mp3Blocker {
    /// The export has video, or FFmpeg has no MP3 encoder.
    NotOffered,
    /// MP3 holds one track: several are kept apart.
    SeveralTracks,
}

impl Editor {
    /// What the export makes, kept to what this file can give.
    pub fn output_choice(&self) -> OutputChoice {
        match self.choices.kind {
            // An audio file comes out as itself.
            _ if self.audio_only => OutputChoice::Video,
            OutputChoice::AudioOnly if self.kept_audio_streams() == 0 => OutputChoice::Video,
            other => other,
        }
    }

    fn kept_audio_streams(&self) -> usize {
        self.kept_tracks().len()
    }

    /// Whether MP3 can be picked for this export, and if not, why.
    pub fn mp3_blocker(&self) -> Option<Mp3Blocker> {
        let no_video = self.audio_only || self.output_choice() == OutputChoice::AudioOnly;
        if !no_video || !mp3_encoder_exists() {
            Some(Mp3Blocker::NotOffered)
        } else if self.kept_audio_streams() > 1 && !self.merges_tracks() {
            Some(Mp3Blocker::SeveralTracks)
        } else {
            None
        }
    }

    pub fn makes_mp3(&self) -> bool {
        self.choices.audio_format == AudioFormatChoice::Mp3 && self.mp3_blocker().is_none()
    }

    /// Whether making MP3 re-encodes a kept track that isn't MP3 already.
    pub fn converts_to_mp3(&self) -> bool {
        self.makes_mp3()
            && self
                .audio_streams
                .iter()
                .zip(&self.audio_codecs)
                .any(|(stream, codec)| {
                    !self.state.tracks.get(*stream).is_removed() && codec != "mp3"
                })
    }

    /// Whether the export cuts on audio frames rather than video keyframes.
    pub fn cuts_on_audio(&self) -> bool {
        self.audio_only || self.output_choice() == OutputChoice::AudioOnly
    }

    /// Whether the export re-encodes the video, for a piece's edits or the whole output.
    pub fn reencodes_any_video(&self) -> bool {
        !self.cuts_on_audio() && (self.reencodes() || self.output_options().reencodes_video())
    }

    pub fn output_options(&self) -> OutputOptions {
        let kind = match self.output_choice() {
            OutputChoice::Video => OutputKind::Video,
            OutputChoice::AudioOnly => OutputKind::AudioOnly,
            OutputChoice::Gif => OutputKind::Gif {
                frame_rate: self.choices.gif_frame_rate.clamp(1, 50),
                long_side: self.choices.gif_size.max(16),
            },
        };
        let size = match (kind, self.choices.size) {
            (OutputKind::Video, SizeChoice::Lines(lines)) if !self.audio_only => {
                SizeLimit::ShortSide(lines)
            }
            (OutputKind::Video, SizeChoice::FileSize) if !self.audio_only => {
                SizeLimit::FileSize(u64::from(self.choices.file_size_mb.max(1)) * 1_000_000)
            }
            _ => SizeLimit::Original,
        };
        OutputOptions {
            kind,
            turn: self.state.turn,
            size,
            audio_shift: if self.audio_only {
                cut::Ticks::ZERO
            } else {
                self.state.audio_shift
            },
            loudness: self.state.loudness,
            metadata: if self.choices.strip_metadata {
                MetadataKeep::Strip
            } else {
                MetadataKeep::Keep
            },
            subtitles: if self.choices.keep_subtitles {
                SubtitleKeep::Keep
            } else {
                SubtitleKeep::Drop
            },
            audio_format: if self.makes_mp3() {
                AudioFormat::Mp3
            } else {
                AudioFormat::Same
            },
        }
    }

    /// The exported file's extension; `None` keeps the source's.
    pub fn output_extension(&self) -> Option<&'static str> {
        match self.output_choice() {
            OutputChoice::Gif => Some("gif"),
            _ if self.makes_mp3() => Some("mp3"),
            OutputChoice::AudioOnly => Some(self.audio_extension()),
            OutputChoice::Video => match self.choices.container {
                _ if self.audio_only => None,
                ContainerChoice::Same => None,
                ContainerChoice::Mp4 => Some("mp4"),
                ContainerChoice::Mkv => Some("mkv"),
                ContainerChoice::Mov => Some("mov"),
            },
        }
    }

    /// The usual file for the kept audio's codec; Matroska for several tracks kept apart.
    pub(super) fn audio_extension(&self) -> &'static str {
        let mut codecs = self
            .audio_streams
            .iter()
            .zip(&self.audio_codecs)
            .filter(|(stream, _)| !self.state.tracks.get(**stream).is_removed())
            .map(|(_, codec)| codec.as_str());
        let first = codecs.next();
        let several = codecs.next().is_some();
        if several && !self.merges_tracks() {
            return "mka";
        }
        match first {
            Some("aac") => "m4a",
            Some("mp3") => "mp3",
            Some("flac") => "flac",
            Some("opus") => "opus",
            Some("vorbis") => "ogg",
            Some("ac3") => "ac3",
            Some("eac3") => "eac3",
            _ => "mka",
        }
    }
}

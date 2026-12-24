//! What the export makes: the choices in the export window turned into the export's options
//! and the file's extension.

use std::sync::OnceLock;

use ::export::{
    AudioFormat, MetadataKeep, OutputKind, OutputOptions, PictureHandling, SizeLimit, SubtitleKeep,
};
use library::{AudioFormatChoice, ContainerChoice, OutputChoice, SizeChoice};

use super::Editor;

/// Whether this FFmpeg can make MP3, looked up once.
fn mp3_encoder_exists() -> bool {
    static EXISTS: OnceLock<bool> = OnceLock::new();
    *EXISTS.get_or_init(media::can_make_mp3)
}

/// Why the audio can't be put in another format just now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatBlocker {
    /// The export has video.
    NotOffered,
    /// The formats hold one track: several are kept apart.
    SeveralTracks,
}

fn audio_format(choice: AudioFormatChoice) -> AudioFormat {
    match choice {
        AudioFormatChoice::Same => AudioFormat::Same,
        AudioFormatChoice::Mp3 => AudioFormat::Mp3,
        AudioFormatChoice::M4a => AudioFormat::M4a,
        AudioFormatChoice::Flac => AudioFormat::Flac,
        AudioFormatChoice::Wav => AudioFormat::Wav,
    }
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

    /// Whether the audio can be put in another format for this export, and if not, why.
    pub fn format_blocker(&self) -> Option<FormatBlocker> {
        let no_video = self.audio_only || self.output_choice() == OutputChoice::AudioOnly;
        if !no_video {
            Some(FormatBlocker::NotOffered)
        } else if self.kept_audio_streams() > 1 && !self.merges_tracks() {
            Some(FormatBlocker::SeveralTracks)
        } else {
            None
        }
    }

    /// Whether `choice` is worth offering: FFmpeg can make it and a kept track isn't in it.
    pub fn offers(&self, choice: AudioFormatChoice) -> bool {
        let format = audio_format(choice);
        (choice != AudioFormatChoice::Mp3 || mp3_encoder_exists())
            && self
                .audio_streams
                .iter()
                .zip(&self.audio_codecs)
                .any(|(stream, codec)| {
                    !self.state.tracks.get(*stream).is_removed() && !format.holds(codec)
                })
    }

    /// The format picked, kept to what this export can do.
    pub fn format_choice(&self) -> AudioFormatChoice {
        let choice = self.choices.audio_format;
        if self.format_blocker().is_none() && self.offers(choice) {
            choice
        } else {
            AudioFormatChoice::Same
        }
    }

    /// Whether the audio is re-encoded into another format.
    pub fn converts_audio(&self) -> bool {
        self.format_choice() != AudioFormatChoice::Same
    }

    /// Whether the export cuts on audio frames rather than video keyframes.
    pub fn cuts_on_audio(&self) -> bool {
        self.audio_only || self.output_choice() == OutputChoice::AudioOnly
    }

    /// Whether the export re-encodes the video, for a piece's edits or the whole output.
    pub fn reencodes_any_video(&self) -> bool {
        !self.cuts_on_audio() && (self.reencodes() || self.output_options().reencodes_video())
    }

    /// Whether the source is a GIF that copying can't export. Each of its frames only paints over
    /// the one before, from the very first on; it can't be tagged as turned, and other formats
    /// don't take it.
    pub fn redraws_gif(&self) -> bool {
        self.is_gif
            && self.output_choice() == OutputChoice::Video
            && (self.state.turn != media::Rotation::None
                || self.output_extension().is_some()
                || self.starts_later_or_joins())
    }

    /// Whether a GIF comes out as one again, which has no quality or bit rate to pick.
    pub fn writes_gif(&self) -> bool {
        self.is_gif && self.output_extension().is_none()
    }

    /// Whether scaling the picture to `lines` on its shorter side makes it smaller; nothing is
    /// scaled up.
    pub fn is_smaller(&self, lines: u32) -> bool {
        self.frame_size()
            .is_none_or(|(width, height)| lines < width.min(height))
    }

    /// The size picked, kept to what this file can give: the choice carries over from others,
    /// and scaling to the size a video already has would re-encode it for nothing.
    pub fn size_choice(&self) -> SizeChoice {
        match self.choices.size {
            SizeChoice::Lines(lines) if !self.is_smaller(lines) => SizeChoice::Original,
            SizeChoice::FileSize if self.writes_gif() => SizeChoice::Original,
            other => other,
        }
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
        let size = match (kind, self.size_choice()) {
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
            picture: if self.redraws_gif() {
                PictureHandling::Reencode
            } else {
                PictureHandling::Copy
            },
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
            audio_format: audio_format(self.format_choice()),
        }
    }

    /// The exported file's extension; `None` keeps the source's.
    pub fn output_extension(&self) -> Option<&'static str> {
        match self.output_choice() {
            OutputChoice::Gif => Some("gif"),
            _ if self.converts_audio() => audio_format(self.format_choice()).extension(),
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

#!/usr/bin/env bash
# Regenerates the test fixtures. Needs an ffmpeg CLI with libx264, libx265 and libopus.
set -euo pipefail
cd "$(dirname "$0")"

ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }
video="testsrc2=size=320x180:rate=25"
tone="sine=frequency=440:sample_rate=48000"

cat > subtitles.srt <<'SRT'
1
00:00:00,500 --> 00:00:01,500
First line

2
00:00:02,000 --> 00:00:03,000
<i>Second</i> line
SRT

# H.264 with B-frames, closed GOP, AAC; the general-purpose fixture.
ff -f lavfi -i "$video:duration=4" -f lavfi -i "$tone:duration=4" \
  -c:v libx264 -preset veryfast -crf 30 -bf 3 -g 25 -keyint_min 25 -sc_threshold 0 -pix_fmt yuv420p \
  -c:a aac -b:a 64k -movflags +faststart h264_bframes.mp4

# HEVC with open GOP and Opus.
ff -f lavfi -i "$video:duration=3" -f lavfi -i "$tone:duration=3" \
  -c:v libx265 -preset ultrafast -crf 32 -x265-params "open-gop=1:keyint=30:min-keyint=30:bframes=3:log-level=error" \
  -c:a libopus -b:a 48k hevc_open_gop.mkv

# Variable frame rate: the first second at 25 fps, then every third frame.
ff -f lavfi -i "$video:duration=3" \
  -vf "select='lt(n\,25)+not(mod(n\,3))'" -fps_mode vfr \
  -c:v libx264 -preset veryfast -crf 30 -pix_fmt yuv420p vfr.mkv

# Interlaced MPEG-2 in MPEG-TS with MP2 audio.
ff -f lavfi -i "testsrc2=size=320x240:rate=25:duration=2" -f lavfi -i "$tone:duration=2" \
  -c:v mpeg2video -b:v 600k -flags +ilme+ildct -top 1 -c:a mp2 -b:a 96k interlaced.ts

# Two audio tracks with languages and an embedded SubRip track.
ff -f lavfi -i "$video:duration=4" -f lavfi -i "$tone:duration=4" -f lavfi -i "sine=frequency=880:sample_rate=44100:duration=4" \
  -i subtitles.srt -map 0 -map 1 -map 2 -map 3 \
  -c:v libx264 -preset veryfast -crf 32 -pix_fmt yuv420p -c:a:0 aac -b:a:0 64k -c:a:1 ac3 -b:a:1 96k -c:s srt \
  -metadata:s:a:0 language=eng -metadata:s:a:1 language=ger -metadata:s:s:0 language=eng \
  -metadata title="Multi track" multi_audio.mkv

# HDR10: 10-bit HEVC, BT.2020 primaries, PQ transfer, mastering metadata.
ff -f lavfi -i "$video:duration=2" \
  -vf "format=yuv420p10le" -c:v libx265 -preset ultrafast -crf 32 \
  -x265-params "colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:range=limited:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400:hdr10=1:log-level=error" \
  -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc hdr10.mkv

# Solid colors in the layouts hardware decoders hand back, for renderer color checks.
ff -f lavfi -i "color=c=red:size=160x90:rate=25:duration=0.12" -c:v rawvideo -pix_fmt nv12 red_nv12.mkv
ff -f lavfi -i "color=c=red:size=160x90:rate=25:duration=0.12" -c:v rawvideo -pix_fmt yuv420p red_yuv420p.mkv

# Cover art: an attached PNG picture next to the video, as downloaded videos often have.
ff -f lavfi -i "color=c=blue:size=64x64" -frames:v 1 cover.png
ff -f lavfi -i "$video:duration=2" -i cover.png -map 0 -map 1 \
  -c:v:0 libx264 -preset veryfast -crf 32 -g 25 -pix_fmt yuv420p -c:v:1 png -disposition:v:1 attached_pic \
  cover_art.mp4
rm cover.png

# The general fixture in MPEG-TS, whose demuxer seeks by decode time.
ff -i h264_bframes.mp4 -c copy -f mpegts h264_bframes.ts

# Stored sideways with a display matrix, as phones record portrait video (needs FFmpeg 6.1+).
ff -display_rotation -90 -i h264_bframes.mp4 -c copy rotated.mp4

# Audio that ends three seconds in, while the video goes on to twenty.
ff -f lavfi -i "testsrc2=size=160x90:rate=25:duration=20" -f lavfi -i "$tone:duration=3" \
  -c:v libx264 -preset veryfast -crf 36 -pix_fmt yuv420p -g 50 -c:a aac -b:a 48k short_audio.mp4

# Audio that only starts four seconds in.
ff -f lavfi -i "testsrc2=size=160x90:rate=25:duration=8" -itsoffset 4 -f lavfi -i "$tone:duration=4" \
  -map 0 -map 1 -c:v libx264 -preset veryfast -crf 36 -pix_fmt yuv420p -g 50 -c:a aac -b:a 48k late_audio.mp4

# An MP3 with album art and tags, as music libraries hold them.
ff -f lavfi -i "color=c=purple:size=300x300" -frames:v 1 album.png
ff -f lavfi -i "$tone:duration=5" -i album.png -map 0 -map 1 -c:a libmp3lame -b:a 64k -ac 1 \
  -c:v png -disposition:v attached_pic -id3v2_version 3 \
  -metadata title="Test Song" -metadata artist="Some Artist" -metadata album="Some Album" song.mp3
rm album.png

# Lossless audio: a 24-bit FLAC (cut by rewriting it), and a WAV whose two channels have no
# named layout, as many WAV files don't.
ff -f lavfi -i "aevalsrc=0.3*sin(2*PI*440*t)+0.05*random(0):s=48000:d=3" -c:a flac \
  -sample_fmt s32 -bits_per_raw_sample 24 deep.flac
ff -f lavfi -i "sine=frequency=440:sample_rate=16000:duration=3" -ac 2 tone.wav

# Surround sound: 5.1 AAC, which MP3 can only hold mixed down to stereo.
ff -f lavfi -i "$tone:duration=2" -af "pan=5.1|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0" \
  -c:a aac -b:a 96k surround.m4a

# Two 5.1 tracks in the layout AC-3 calls 5.1(side), each a tone in one channel.
ff -f lavfi -i "testsrc2=size=160x90:rate=25:duration=2" \
  -f lavfi -i "aevalsrc=0.4*sin(2*PI*440*t)|0|0|0|0|0:s=48000:d=2:c=5.1(side)" \
  -f lavfi -i "aevalsrc=0|0|0|0|0.4*sin(2*PI*880*t)|0:s=48000:d=2:c=5.1(side)" \
  -map 0 -map 1 -map 2 -c:v libx264 -preset veryfast -crf 36 -pix_fmt yuv420p \
  -c:a ac3 -b:a 192k two_surround.mkv

# The container and the video disagree on the shape of the pixels, as in many DVD rips.
ff -f lavfi -i "testsrc2=size=160x90:rate=25:duration=1" -vf setsar=12/11 \
  -c:v libx264 -preset veryfast -crf 36 -pix_fmt yuv420p one_shape.mp4
ff -i one_shape.mp4 -c copy -aspect 160:67 pixel_shapes.mkv
rm one_shape.mp4

# One flat color, RGB 16/160/64, stored in ways that are easily converted wrong: full range as
# phones record, HD without tags, and RGB. HDR10 grey at SDR white (203 nits).
flat="color=c=0x10A040:rate=25:duration=2"
x264="-c:v libx264 -preset veryfast -qp 8 -g 25"
ff -f lavfi -i "$flat:size=160x90,format=gbrp" -vf "scale=out_color_matrix=bt709:out_range=pc,format=yuvj420p" \
  $x264 -colorspace bt709 -color_range pc full_range.mp4
ff -f lavfi -i "$flat:size=1280x720,format=gbrp" -vf "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
setparams=colorspace=unknown:range=unknown" $x264 untagged_hd.mp4
ff -f lavfi -i "$flat:size=160x90,format=gbrp" -c:v libx264rgb -preset veryfast -qp 0 -g 25 -pix_fmt rgb24 rgb.mkv
ff -f lavfi -i "color=c=black:rate=25:duration=1:size=160x90,format=yuv420p10le,geq=lum=573:cb=512:cr=512" \
  -c:v libx265 -x265-params "colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:range=limited:log-level=error" \
  -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc hdr_white.mkv

# Bare video without a container or any timestamps, as some cameras write.
ff -i h264_bframes.mp4 -an -c copy -bsf:v h264_mp4toannexb raw.h264

# Truncated: the general fixture cut off partway through its media data.
head -c 40000 h264_bframes.mp4 > truncated.mp4

rm subtitles.srt
ls -l

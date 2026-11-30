#!/bin/sh
# Makes the compressed video the Video processor's tests read: ten frames of FFmpeg's
# test pattern in each format `foxglove.CompressedVideo` names, from real encoders, with a
# keyframe every five frames and no B-frames, as a robot's camera sends them.
#
#   h264-x264.h264         libx264, Annex B, an access unit delimiter before each frame
#   h264-videotoolbox.h264 macOS's own encoder (VideoToolbox): its SPS leaves out the
#                          bitstream restriction, so the processor rewrites it
#   h264-videotoolbox-vui.h264
#                          the same at High profile with its colours said: a VUI with
#                          no bitstream restriction, which the rewrite adds to
#   h265-x265.hevc         libx265, Annex B, an access unit delimiter before each frame
#   vp9.ivf                libvpx-vp9, profile 0, in IVF
#   av1.ivf                SVT-AV1, in IVF
#
# Run from this folder with FFmpeg 7 or later (Homebrew's has every encoder named), only
# to change them: the tests check exact bytes and codec strings read from these files.
# `ffprobe -show_streams <file>` gives the profile and level each codec string encodes.
set -eu
pattern="testsrc2=size=320x240:rate=30:duration=0.3334"
common="-nostdin -y -hide_banner -loglevel error -f lavfi -i $pattern -frames:v 10 -pix_fmt yuv420p"
ffmpeg $common -c:v libx264 -profile:v baseline -g 5 -bf 0 -x264-params scenecut=0 \
  -bsf:v h264_metadata=aud=insert -f h264 h264-x264.h264
ffmpeg $common -c:v h264_videotoolbox -profile:v main -g 5 -bf 0 -realtime 1 \
  -bsf:v h264_metadata=aud=insert -f h264 h264-videotoolbox.h264
ffmpeg $common -color_primaries bt709 -color_trc bt709 -colorspace bt709 \
  -c:v h264_videotoolbox -profile:v high -g 5 -bf 0 -realtime 1 \
  -bsf:v h264_metadata=aud=insert -f h264 h264-videotoolbox-vui.h264
ffmpeg $common -c:v libx265 -g 5 -bf 0 -x265-params "keyint=5:min-keyint=5:scenecut=0:bframes=0:log-level=error" \
  -bsf:v hevc_metadata=aud=insert -f hevc h265-x265.hevc
ffmpeg $common -c:v libvpx-vp9 -g 5 -keyint_min 5 -b:v 200k -deadline realtime -f ivf vp9.ivf
ffmpeg $common -c:v libsvtav1 -g 5 -preset 12 -svtav1-params "keyint=5" -f ivf av1.ivf

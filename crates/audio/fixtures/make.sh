#!/bin/bash
# Makes the reference audio the decoders are checked against: a tone encoded by ffmpeg
# in every format `foxglove.CompressedAudio` names, and what ffmpeg's own decoders make
# of the very same bytes. Run only after a deliberate change; the files are committed.
#
#   cd crates/audio/fixtures && ./make.sh
#
# Needs ffmpeg built with libopus (Homebrew's is) and python3.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }

# One second of a 440 Hz tone at half of full scale, and a 660 Hz one on the right.
ff -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=1" -af volume=0.5 \
  -ac 1 "$work/mono48.wav"
ff -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=1" \
  -f lavfi -i "sine=frequency=660:sample_rate=48000:duration=1" \
  -filter_complex "[0][1]amerge=inputs=2,volume=0.5" -ac 2 "$work/stereo48.wav"
ff -f lavfi -i "sine=frequency=440:sample_rate=8000:duration=1" -af volume=0.5 \
  -ac 1 "$work/mono8.wav"

# Opus: raw packets of 20 ms from Ogg, and libopus's decode at 48 kHz.
ff -i "$work/mono48.wav" -c:a libopus -b:a 64k -frame_duration 20 "$work/mono.ogg"
ff -i "$work/stereo48.wav" -c:a libopus -b:a 96k -frame_duration 20 "$work/stereo.ogg"
for name in mono stereo; do
  python3 -I ogg_packets.py "$work/$name.ogg" "opus-$name.packets" "opus-$name.preskip"
  ff -c:a libopus -i "$work/$name.ogg" -f s16le -ar 48000 "opus-$name.pcm"
done

# AAC-LC in ADTS frames, and ffmpeg's decode.
ff -i "$work/mono48.wav" -c:a aac -profile:a aac_low -b:a 96k -f adts aac-mono.adts
ff -i aac-mono.adts -f s16le aac-mono.pcm
ff -i "$work/stereo48.wav" -c:a aac -profile:a aac_low -b:a 128k -f adts aac-stereo.adts
ff -i aac-stereo.adts -f s16le aac-stereo.pcm

# G.726 at each rate. ffmpeg writes codewords from the most significant bit, as AAL2
# packs them; RFC 3551 packs them from the least, which `repack.py` makes of the same
# codewords. ffmpeg's `g726` and `g726le` decoders read the two.
for bits in 2 3 4 5; do
  kbps=$((bits * 8))
  ff -i "$work/mono8.wav" -c:a g726 -b:a "${kbps}k" -f g726 "aal2-g726-$kbps.raw"
  ff -f g726 -code_size "$bits" -sample_rate 8000 -i "aal2-g726-$kbps.raw" \
    -f s16le "aal2-g726-$kbps.pcm"
  python3 -I repack.py "$bits" "aal2-g726-$kbps.raw" "g726-$kbps.raw"
  ff -f g726le -code_size "$bits" -sample_rate 8000 -i "g726-$kbps.raw" \
    -f s16le "g726-$kbps.pcm"
done

"""A recording of sound for the end-to-end tests of the Audio panel, written fresh for
each run by `e2e/live-audio.spec.ts`. Ten seconds from a fixed start:

- `/audio` (foxglove.RawAudio, JSON with its schema, so `data` is base64): 16 kHz mono
  `pcm-s16`, 20 ms a message: a 440 Hz tone at half of full scale, silent from 4 s to
  6 s, so the waveform has a gap where the sound stops.
- `/voice` (foxglove.CompressedAudio, JSON with its schema): the Opus packets of
  `crates/audio/fixtures/opus-stereo.packets`, one a message every 20 ms from the start,
  each a raw packet as Foxglove's schema has it, with no rate or channels: a second of a
  440 Hz tone on the left and 660 Hz on the right, repeated for the ten seconds.

Usage: uv run --with mcap==1.6.0 python -I make_audio_recording.py out.mcap
"""

import base64
import json
import math
import struct
import sys
from pathlib import Path

from mcap.writer import CompressionType, Writer

START_NS = 1_796_000_000_000_000_000
LENGTH_S = 10
RATE = 16_000
FRAMES = 320  # 20 ms
OPUS = Path(__file__).resolve().parents[4] / "crates" / "audio" / "fixtures" / "opus-stereo.packets"

SCHEMA = {
    "type": "object",
    "properties": {
        "timestamp": {
            "type": "object",
            "properties": {"sec": {"type": "integer"}, "nsec": {"type": "integer"}},
        },
        "data": {"type": "string", "contentEncoding": "base64"},
        "format": {"type": "string"},
        "sample_rate": {"type": "integer"},
        "number_of_channels": {"type": "integer"},
    },
}


COMPRESSED = {
    "type": "object",
    "properties": {
        "timestamp": {
            "type": "object",
            "properties": {"sec": {"type": "integer"}, "nsec": {"type": "integer"}},
        },
        "data": {"type": "string", "contentEncoding": "base64"},
        "format": {"type": "string"},
    },
}


def main(path):
    with open(path, "wb") as f:
        w = Writer(f, compression=CompressionType.ZSTD, chunk_size=1 << 20)
        w.start(profile="", library="disrupt end-to-end tests")
        schema = w.register_schema(
            "foxglove.RawAudio", "jsonschema", json.dumps(SCHEMA).encode()
        )
        audio = w.register_channel("/audio", "json", schema)
        for i in range(LENGTH_S * RATE // FRAMES):
            first = i * FRAMES
            t = START_NS + first * 1_000_000_000 // RATE
            silent = 4 <= first / RATE < 6
            samples = [
                0 if silent else int(16384 * math.sin(2 * math.pi * 440 * (first + n) / RATE))
                for n in range(FRAMES)
            ]
            sec, nsec = divmod(t, 1_000_000_000)
            message = {
                "timestamp": {"sec": sec, "nsec": nsec},
                "data": base64.b64encode(struct.pack(f"<{FRAMES}h", *samples)).decode(),
                "format": "pcm-s16",
                "sample_rate": RATE,
                "number_of_channels": 1,
            }
            w.add_message(audio, log_time=t, publish_time=t, data=json.dumps(message).encode())

        compressed = w.register_schema(
            "foxglove.CompressedAudio", "jsonschema", json.dumps(COMPRESSED).encode()
        )
        voice = w.register_channel("/voice", "json", compressed)
        packets = opus_packets(OPUS.read_bytes())
        for i in range(LENGTH_S * 50):
            t = START_NS + i * 20_000_000
            sec, nsec = divmod(t, 1_000_000_000)
            message = {
                "timestamp": {"sec": sec, "nsec": nsec},
                "data": base64.b64encode(packets[i % len(packets)]).decode(),
                "format": "opus",
            }
            w.add_message(voice, log_time=t, publish_time=t, data=json.dumps(message).encode())
        w.finish()


def opus_packets(data):
    """The packets `ogg_packets.py` wrote, each a little-endian u32 length and its bytes."""
    packets = []
    at = 0
    while at + 4 <= len(data):
        (length,) = struct.unpack_from("<I", data, at)
        packets.append(data[at + 4 : at + 4 + length])
        at += 4 + length
    return packets


if __name__ == "__main__":
    main(sys.argv[1])

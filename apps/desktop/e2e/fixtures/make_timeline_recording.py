"""A recording for the end-to-end tests of the timeline, written fresh for each run by
`e2e/live-timeline.spec.ts`. Twenty seconds from a fixed start, every message known in
advance, all JSON:

- `/steady` (demo.Steady) at 100 Hz, except for a dropout made on purpose: its last
  message before the dropout is logged 7.250 s in and the next 9.750 s in, so the
  timeline must show a gap from 7.250 s to 9.750 s. 1,752 messages.
- `/slow` (demo.Slow) at 2 Hz, never quiet. 41 messages.
- `/lane/0` to `/lane/29` (demo.Lane) at 10 Hz, more topics than the timeline shows at
  its first height, so its rows must scroll. 201 messages each.
- `/video/camera` (foxglove.CompressedImage): a 16 × 9 PNG of one colour twice a second,
  red for the first five seconds, then green, blue and amber. 41 messages.
- `/video/h264` (foxglove.CompressedVideo): the ten frames of x264's test stream in
  `crates/live/fixtures/video/`, ten a second from 2.000 s, keyframes at 2.000 s and
  2.500 s. 10 messages.
- `/rosout` (foxglove.Log): info from `/arm` every second, debug from `/arm` at 3.000 s,
  a warning from `/camera` at 5.000 s ("late frame") and an error from `/arm` at
  12.500 s ("joint 3 over its limit"). 24 messages.

Each topic's schema says its one field, `at_ms`, so a path to it can be plotted.

Three metadata records: two events (`lift`, a grasp from 3.000 s to 4.500 s, in
nanoseconds; `dropout`, a fault from 7.250 s lasting 2.5 s, in seconds), and one that says
no time and so is no event.

Usage: uv run --with mcap==1.6.0 python -I make_timeline_recording.py out.mcap
"""

import base64
import json
import os
import struct
import sys
import zlib

from mcap.writer import CompressionType, Writer

START_NS = 1_796_000_000_000_000_000
LENGTH_S = 20
MS = 1_000_000


AT_MS = b'{"type":"object","properties":{"at_ms":{"type":"number"}}}'


def schema(w, name, definition=AT_MS):
    return w.register_schema(name, "jsonschema", definition)


CAMERA = (
    b'{"type":"object","properties":{"format":{"type":"string"},'
    b'"data":{"type":"string","contentEncoding":"base64"}}}'
)
VIDEO = (
    b'{"type":"object","properties":{"timestamp":{"type":"object","properties":'
    b'{"sec":{"type":"integer"},"nsec":{"type":"integer"}}},"format":{"type":"string"},'
    b'"data":{"type":"string","contentEncoding":"base64"}}}'
)
COLOURS = [(239, 68, 68), (34, 197, 94), (59, 130, 246), (245, 158, 11)]
H264 = os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "../../../../crates/live/fixtures/video/h264-x264.h264",
)


def png(rgb, width=16, height=9):
    """A PNG of one colour."""

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    rows = b"".join(b"\x00" + bytes(rgb) * width for _ in range(height))
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


def access_units(stream):
    """An Annex B stream cut at each access unit delimiter, start code included."""
    starts = []
    i = 0
    while i + 4 <= len(stream):
        if stream[i : i + 3] == b"\x00\x00\x01":
            if stream[i + 3] & 0x1F == 9:
                starts.append(i - 1 if i > 0 and stream[i - 1] == 0 else i)
            i += 3
        else:
            i += 1
    return [stream[a:b] for a, b in zip(starts, starts[1:] + [len(stream)])]


def seconds(ns):
    """`ns` as seconds in decimal, to the nanosecond."""
    return f"{ns // 1_000_000_000}.{ns % 1_000_000_000:09d}"


def main(path):
    messages = []
    with open(path, "wb") as f:
        w = Writer(f, compression=CompressionType.ZSTD, chunk_size=1 << 16)
        w.start(profile="", library="disrupt end-to-end tests")
        steady = w.register_channel("/steady", "json", schema(w, "demo.Steady"))
        slow = w.register_channel("/slow", "json", schema(w, "demo.Slow"))
        lane_schema = schema(w, "demo.Lane")
        rosout = w.register_channel(
            "/rosout", "json", schema(w, "foxglove.Log", b'{"type":"object"}')
        )
        lanes = [
            w.register_channel(f"/lane/{i}", "json", lane_schema) for i in range(30)
        ]
        for i in range(LENGTH_S * 100 + 1):
            ms = i * 10
            if 7_250 < ms < 9_750:
                continue
            messages.append((ms, steady))
        for i in range(LENGTH_S * 2 + 1):
            messages.append((i * 500, slow))
        for lane in lanes:
            for i in range(LENGTH_S * 10 + 1):
                messages.append((i * 100, lane))
        said = {}
        for i in range(LENGTH_S + 1):
            said[i * 1000] = (2, "/arm", f"step {i}")
        said[3_000 + 1] = (1, "/arm", "tick")
        said[5_000 + 1] = (3, "/camera", "late frame")
        said[12_500] = (4, "/arm", "joint 3 over its limit")
        for ms in said:
            messages.append((ms, rosout))
        camera = w.register_channel(
            "/video/camera", "json", schema(w, "foxglove.CompressedImage", CAMERA)
        )
        video = w.register_channel(
            "/video/h264", "json", schema(w, "foxglove.CompressedVideo", VIDEO)
        )
        for i in range(LENGTH_S * 2 + 1):
            messages.append((i * 500, camera))
        with open(H264, "rb") as f:
            units = access_units(f.read())
        for i in range(len(units)):
            messages.append((2_000 + i * 100, video))
        messages.sort(key=lambda m: (m[0], m[1]))
        for ms, channel in messages:
            t = START_NS + ms * MS
            if channel == rosout:
                level, name, text = said[ms]
                data = {
                    "timestamp": {"sec": t // 1_000_000_000, "nsec": t % 1_000_000_000},
                    "level": level,
                    "message": text,
                    "name": name,
                    "file": "",
                    "line": 0,
                }
            elif channel == camera:
                colour = COLOURS[min(3, ms // 5_000)]
                data = {
                    "format": "png",
                    "data": base64.b64encode(png(colour)).decode(),
                }
            elif channel == video:
                data = {
                    "timestamp": {"sec": t // 1_000_000_000, "nsec": t % 1_000_000_000},
                    "format": "h264",
                    "data": base64.b64encode(units[(ms - 2_000) // 100]).decode(),
                }
            else:
                data = {"at_ms": ms}
            w.add_message(
                channel,
                log_time=t,
                publish_time=t,
                data=json.dumps(data).encode(),
            )
        w.add_metadata(
            "lift",
            {
                "start_ns": str(START_NS + 3_000 * MS),
                "end_ns": str(START_NS + 4_500 * MS),
                "type": "grasp",
                "arm": "left",
            },
        )
        w.add_metadata(
            "dropout",
            {
                "start_time": seconds(START_NS + 7_250 * MS),
                "duration": "2.5",
                "type": "fault",
            },
        )
        w.add_metadata("made by", {"script": "make_timeline_recording.py"})
        w.finish()


if __name__ == "__main__":
    main(sys.argv[1])

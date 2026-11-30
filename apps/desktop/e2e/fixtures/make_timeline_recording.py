"""A recording for the end-to-end tests of the timeline, written fresh for each run by
`e2e/live-timeline.spec.ts`. Twenty seconds from a fixed start, every message known in
advance, all JSON:

- `/steady` (demo.Steady) at 100 Hz, except for a dropout made on purpose: its last
  message before the dropout is logged 7.250 s in and the next 9.750 s in, so the
  timeline must show a gap from 7.250 s to 9.750 s. 1,752 messages.
- `/slow` (demo.Slow) at 2 Hz, never quiet. 41 messages.
- `/lane/0` to `/lane/29` (demo.Lane) at 10 Hz, more topics than the timeline shows at
  its first height, so its rows must scroll. 201 messages each.

Usage: uv run --with mcap==1.6.0 python -I make_timeline_recording.py out.mcap
"""

import json
import sys

from mcap.writer import CompressionType, Writer

START_NS = 1_796_000_000_000_000_000
LENGTH_S = 20
MS = 1_000_000


def schema(w, name):
    return w.register_schema(name, "jsonschema", b'{"type":"object"}')


def main(path):
    messages = []
    with open(path, "wb") as f:
        w = Writer(f, compression=CompressionType.ZSTD, chunk_size=1 << 16)
        w.start(profile="", library="disrupt end-to-end tests")
        steady = w.register_channel("/steady", "json", schema(w, "demo.Steady"))
        slow = w.register_channel("/slow", "json", schema(w, "demo.Slow"))
        lane_schema = schema(w, "demo.Lane")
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
        messages.sort(key=lambda m: (m[0], m[1]))
        for ms, channel in messages:
            t = START_NS + ms * MS
            w.add_message(
                channel,
                log_time=t,
                publish_time=t,
                data=json.dumps({"at_ms": ms}).encode(),
            )
        w.finish()


if __name__ == "__main__":
    main(sys.argv[1])

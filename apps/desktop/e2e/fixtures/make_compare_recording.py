"""Two runs of one robot for the end-to-end test of comparing recordings, written fresh
for each run by `e2e/live-timeline.spec.ts`. Twelve seconds from a fixed start, every
message known in advance, all JSON. The robot drives along x at a metre a second; a run
written with a lead of `lead_ms` is that far ahead of a run written with none, so a run
with a lead of 1500 lines up with one with none once it is slid 1.5 s later.

At a time `t` into the file, the robot has driven `d = t + lead` metres:

- `/tf` (foxglove.FrameTransform), 100 Hz: `map` places `base_link` at x = d.
- `/scan` (foxglove.LaserScan) in `base_link`, 10 Hz: four ranges of 1 m.
- `/gps/fix` (foxglove.LocationFix), 10 Hz: d metres north of 37.43 N, 122.17 W.
- `/value` (demo.Value), 100 Hz: `d`, in metres, for a Plot.
- `/step` (demo.Step), 100 Hz: `step`, the whole metres driven, for State Transitions.

One event, `go`, where the robot has driven 2 m: 2.000 s into a run with no lead, 0.500 s
into one with a lead of 1500 ms.

Usage: uv run --with mcap==1.6.0 python -I make_compare_recording.py out.mcap lead_ms
"""

import json
import sys

from mcap.writer import CompressionType, Writer

START_NS = 1_796_000_000_000_000_000
LENGTH_MS = 12_000
MS = 1_000_000
LAT0, LON0 = 37.43, -122.17
M_PER_DEG_LAT = 111_320.0
ANY = b'{"type":"object"}'


def stamp(t_ns):
    return {"sec": t_ns // 1_000_000_000, "nsec": t_ns % 1_000_000_000}


def main(path, lead_ms):
    with open(path, "wb") as f:
        w = Writer(f, compression=CompressionType.ZSTD, chunk_size=1 << 16)
        w.start(profile="", library="disrupt end-to-end tests")

        def channel(topic, schema, definition=ANY):
            return w.register_channel(
                topic,
                "json",
                w.register_schema(schema, "jsonschema", definition),
            )

        tf = channel("/tf", "foxglove.FrameTransform")
        scan = channel("/scan", "foxglove.LaserScan")
        gps = channel("/gps/fix", "foxglove.LocationFix")
        value = channel(
            "/value",
            "demo.Value",
            b'{"type":"object","properties":{"metres":{"type":"number"}}}',
        )
        step = channel(
            "/step",
            "demo.Step",
            b'{"type":"object","properties":{"step":{"type":"integer"}}}',
        )
        for ms in range(0, LENGTH_MS + 1, 10):
            t = START_NS + ms * MS
            # Whole millimetres, so both runs write the same numbers at the same place.
            mm = ms + lead_ms
            d = mm / 1000
            messages = [
                (
                    tf,
                    {
                        "timestamp": stamp(t),
                        "parent_frame_id": "map",
                        "child_frame_id": "base_link",
                        "translation": {"x": d, "y": 0, "z": 0},
                        "rotation": {"x": 0, "y": 0, "z": 0, "w": 1},
                    },
                ),
                (value, {"metres": d}),
                (step, {"step": mm // 1000}),
            ]
            if ms % 100 == 0:
                messages.append(
                    (
                        scan,
                        {
                            "timestamp": stamp(t),
                            "frame_id": "base_link",
                            "pose": {
                                "position": {"x": 0, "y": 0, "z": 0},
                                "orientation": {"x": 0, "y": 0, "z": 0, "w": 1},
                            },
                            "start_angle": 0,
                            "end_angle": 4.71238898038469,
                            "ranges": [1, 1, 1, 1],
                            "intensities": [],
                        },
                    )
                )
                messages.append(
                    (
                        gps,
                        {
                            "timestamp": stamp(t),
                            "frame_id": "gps",
                            "latitude": LAT0 + d / M_PER_DEG_LAT,
                            "longitude": LON0,
                            "altitude": 28.0,
                            "position_covariance": [0] * 9,
                            "position_covariance_type": 0,
                        },
                    )
                )
            for ch, data in messages:
                w.add_message(
                    ch, log_time=t, publish_time=t, data=json.dumps(data).encode()
                )
        go_ms = 2_000 - lead_ms
        w.add_metadata(
            "go",
            {
                "start_ns": str(START_NS + go_ms * MS),
                "end_ns": str(START_NS + go_ms * MS),
                "type": "start",
            },
        )
        w.finish()


if __name__ == "__main__":
    main(sys.argv[1], int(sys.argv[2]))

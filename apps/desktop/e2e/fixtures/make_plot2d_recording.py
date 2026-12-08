"""A recording for the end-to-end tests of the 2D Plot panel, written fresh for each run
by `e2e/live-2d-plot.spec.ts`. Five seconds from a fixed start:

- `/plot2d` (JSON with its schema), one message a second in Foxglove's shape for the
  2D Plot: a line `planned` from (0, 0) to (10, 10) through (5, 5 + k) for the k-th
  message, three `cones` points at (2, 8), (5, 2) and (8, 8), and a square `zone` from
  (6, 0) to (9, 3); titled `Path`, with the axes `x (m)` and `y (m)`.

Usage: uv run --with mcap==1.6.0 python -I make_plot2d_recording.py out.mcap
"""

import json
import sys

from mcap.writer import CompressionType, Writer

START_NS = 1_796_000_000_000_000_000
MESSAGES = 5

POINT = {"type": "object", "properties": {"x": {"type": "number"}, "y": {"type": "number"}}}
SERIES = {
    "type": "object",
    "properties": {
        "label": {"type": "string"},
        "order": {"type": "number"},
        "borderColor": {"type": "string"},
        "backgroundColor": {"type": "string"},
        "pointRadius": {"type": "number"},
        "data": {"type": "array", "items": POINT},
    },
}
SCHEMA = {
    "type": "object",
    "properties": {
        "title": {"type": "string"},
        "xAxisLabel": {"type": "string"},
        "yAxisLabel": {"type": "string"},
        "lines": {"type": "array", "items": SERIES},
        "points": {"type": "array", "items": SERIES},
        "polygons": {"type": "array", "items": SERIES},
    },
}


def main(path):
    with open(path, "wb") as f:
        w = Writer(f, compression=CompressionType.ZSTD, chunk_size=1 << 20)
        w.start(profile="", library="disrupt end-to-end tests")
        schema = w.register_schema("PlotMessage", "jsonschema", json.dumps(SCHEMA).encode())
        channel = w.register_channel("/plot2d", "json", schema)
        for k in range(MESSAGES):
            t = START_NS + k * 1_000_000_000
            message = {
                "title": "Path",
                "xAxisLabel": "x (m)",
                "yAxisLabel": "y (m)",
                "lines": [
                    {
                        "label": "planned",
                        "borderColor": "#ff0000",
                        "data": [{"x": 0, "y": 0}, {"x": 5, "y": 5 + k}, {"x": 10, "y": 10}],
                    }
                ],
                "points": [
                    {
                        "label": "cones",
                        "pointRadius": 4,
                        "data": [{"x": 2, "y": 8}, {"x": 5, "y": 2}, {"x": 8, "y": 8}],
                    }
                ],
                "polygons": [
                    {
                        "label": "zone",
                        "data": [{"x": 6, "y": 0}, {"x": 9, "y": 0}, {"x": 9, "y": 3}, {"x": 6, "y": 3}],
                    }
                ],
            }
            w.add_message(channel, log_time=t, publish_time=t, data=json.dumps(message).encode())
        w.finish()


if __name__ == "__main__":
    main(sys.argv[1])

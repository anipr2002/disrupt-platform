"""A small recording for the end-to-end tests of a recording in the app, written fresh
for each run by `e2e/recording.ts`. Twenty seconds from a fixed start, every message
known in advance:

- `/demo/sine` (std_msgs/msg/Float64, CDR): sin(2 pi t / 4) at 50 Hz, the topic the
  path field offers whole as `/demo/sine.data`.
- `/demo/cosine` (std_msgs/msg/Float64, CDR): cos(2 pi t / 4) at 50 Hz, a second such
  topic, to drag onto a plot of the first.
- `/demo/array` (JSON, `values`): always [10, 20, 30, 40, 50], at 10 Hz, for a path that
  picks an element by a variable, `/demo/array.values[$i]`.
- `/gps/fix` (sensor_msgs/msg/NavSatFix, CDR): one fix a tenth of a second, walking north
  from 37.43 N, 122.17 W at a metre a second, for the Map panel.
- `/scan` (sensor_msgs/msg/LaserScan, CDR) in frame `laser`, at 10 Hz, with no `/tf` in
  the recording at all, for the 3D panel drawing in the first message's frame.

Usage: uv run --with mcap==1.6.0 python -I make_recording.py out.mcap
"""

import json
import math
import struct
import sys

from mcap.writer import CompressionType, Writer

START_NS = 1_796_000_000_000_000_000
LENGTH_S = 20
LAT0, LON0 = 37.43, -122.17
M_PER_DEG_LAT = 111_320.0

HEADER = """================================================================================
MSG: std_msgs/Header
builtin_interfaces/Time stamp
string frame_id
================================================================================
MSG: builtin_interfaces/Time
int32 sec
uint32 nanosec
"""

NAVSATFIX = (
    """std_msgs/Header header
sensor_msgs/NavSatStatus status
float64 latitude
float64 longitude
float64 altitude
float64[9] position_covariance
uint8 COVARIANCE_TYPE_UNKNOWN=0
uint8 COVARIANCE_TYPE_APPROXIMATED=1
uint8 COVARIANCE_TYPE_DIAGONAL_KNOWN=2
uint8 COVARIANCE_TYPE_KNOWN=3
uint8 position_covariance_type
"""
    + HEADER
    + """================================================================================
MSG: sensor_msgs/NavSatStatus
int8 STATUS_NO_FIX=-1
int8 STATUS_FIX=0
int8 status
uint16 service
"""
)

LASERSCAN = (
    """std_msgs/Header header
float32 angle_min
float32 angle_max
float32 angle_increment
float32 time_increment
float32 scan_time
float32 range_min
float32 range_max
float32[] ranges
float32[] intensities
"""
    + HEADER
)


def header(t_ns, frame):
    """A ROS 2 header in CDR, after the encapsulation; ends wherever the string ends."""
    sec, nsec = divmod(t_ns, 1_000_000_000)
    name = frame.encode() + b"\0"
    return struct.pack("<iII", sec, nsec, len(name)) + name


def pad(body, to):
    return body + b"\0" * (-len(body) % to)


def fix(t_ns, lat, lon):
    body = pad(header(t_ns, "gps"), 1)
    body += struct.pack("<b", 0)  # status
    body = pad(body, 2) + struct.pack("<H", 1)  # service
    body = pad(body, 8) + struct.pack("<3d", lat, lon, 28.0)
    body += struct.pack("<9d", 4.0, 0, 0, 0, 4.0, 0, 0, 0, 9.0)
    body += struct.pack("<B", 2)
    return b"\x00\x01\x00\x00" + body


def scan(t_ns):
    count = 90
    ranges = [2.0 + 0.5 * math.sin(4 * math.pi * i / count) for i in range(count)]
    body = pad(header(t_ns, "laser"), 4)
    step = 2 * math.pi / count
    body += struct.pack("<7f", -math.pi, math.pi - step, step, 0.0, 0.1, 0.1, 10.0)
    body += struct.pack(f"<I{count}f", count, *ranges)
    body += struct.pack("<I", 0)
    return b"\x00\x01\x00\x00" + body


def float64(value):
    return b"\x00\x01\x00\x00" + struct.pack("<d", value)


def json_schema(properties):
    return json.dumps({"type": "object", "properties": properties}).encode()


def main(path):
    with open(path, "wb") as f:
        w = Writer(f, compression=CompressionType.ZSTD, chunk_size=1 << 20)
        w.start(profile="", library="disrupt end-to-end tests")
        number_schema = w.register_schema(
            "std_msgs/msg/Float64", "ros2msg", b"float64 data\n"
        )
        array_schema = w.register_schema(
            "demo.Array",
            "jsonschema",
            json_schema({"values": {"type": "array", "items": {"type": "number"}}}),
        )
        fix_schema = w.register_schema(
            "sensor_msgs/msg/NavSatFix", "ros2msg", NAVSATFIX.encode()
        )
        scan_schema = w.register_schema(
            "sensor_msgs/msg/LaserScan", "ros2msg", LASERSCAN.encode()
        )
        sine = w.register_channel("/demo/sine", "cdr", number_schema)
        cosine = w.register_channel("/demo/cosine", "cdr", number_schema)
        array = w.register_channel("/demo/array", "json", array_schema)
        gps = w.register_channel("/gps/fix", "cdr", fix_schema)
        laser = w.register_channel("/scan", "cdr", scan_schema)

        for i in range(LENGTH_S * 50 + 1):
            t = START_NS + i * 20_000_000
            value = math.sin(2 * math.pi * (i / 50) / 4)
            w.add_message(
                sine, log_time=t, publish_time=t, data=float64(value)
            )
            value = math.cos(2 * math.pi * (i / 50) / 4)
            w.add_message(
                cosine, log_time=t, publish_time=t, data=float64(value)
            )
        for i in range(LENGTH_S * 10 + 1):
            t = START_NS + i * 100_000_000
            w.add_message(
                array,
                log_time=t,
                publish_time=t,
                data=json.dumps({"values": [10, 20, 30, 40, 50]}).encode(),
            )
            north = i * 0.1  # a metre a second
            w.add_message(
                gps, log_time=t, publish_time=t, data=fix(t, LAT0 + north / M_PER_DEG_LAT, LON0)
            )
            w.add_message(laser, log_time=t, publish_time=t, data=scan(t))
        w.finish()


if __name__ == "__main__":
    main(sys.argv[1])

"""A recording of a camera for the end-to-end tests of the 3D panel's camera pictures,
written fresh for each run by `e2e/live-cameras.spec.ts`. Ten seconds from a fixed start,
every message known in advance:

- `/camera/image` (sensor_msgs/msg/Image, CDR) in frame `camera`, at 10 Hz: 64 x 48
  pixels, `rgb8`, the left half pure red and the right half pure green, so a picture
  drawn mirrored shows.
- `/camera/camera_info` (sensor_msgs/msg/CameraInfo, CDR) in frame `camera`, at 10 Hz:
  64 x 48, 60 degrees across, no distortion.

There is no `/tf`: the 3D panel draws in the first message's frame, `camera`.

Usage: uv run --with mcap==1.6.0 python -I make_camera_recording.py out.mcap
"""

import math
import struct
import sys

from mcap.writer import CompressionType, Writer

START_NS = 1_796_000_000_000_000_000
LENGTH_S = 10
WIDTH, HEIGHT = 64, 48

HEADER = """================================================================================
MSG: std_msgs/Header
builtin_interfaces/Time stamp
string frame_id
================================================================================
MSG: builtin_interfaces/Time
int32 sec
uint32 nanosec
"""

IMAGE = (
    """std_msgs/Header header
uint32 height
uint32 width
string encoding
uint8 is_bigendian
uint32 step
uint8[] data
"""
    + HEADER
)

CAMERA_INFO = (
    """std_msgs/Header header
uint32 height
uint32 width
string distortion_model
float64[] d
float64[9] k
float64[9] r
float64[12] p
uint32 binning_x
uint32 binning_y
sensor_msgs/RegionOfInterest roi
"""
    + HEADER
    + """================================================================================
MSG: sensor_msgs/RegionOfInterest
uint32 x_offset
uint32 y_offset
uint32 height
uint32 width
bool do_rectify
"""
)


def header(t_ns, frame):
    """A ROS 2 header in CDR, after the encapsulation; ends wherever the string ends."""
    sec, nsec = divmod(t_ns, 1_000_000_000)
    name = frame.encode() + b"\0"
    return struct.pack("<iII", sec, nsec, len(name)) + name


def pad(body, to):
    return body + b"\0" * (-len(body) % to)


def string(text):
    data = text.encode() + b"\0"
    return struct.pack("<I", len(data)) + data


def image(t_ns):
    row = (b"\xff\x00\x00" * (WIDTH // 2)) + (b"\x00\xff\x00" * (WIDTH // 2))
    data = row * HEIGHT
    body = pad(header(t_ns, "camera"), 4)
    body += struct.pack("<II", HEIGHT, WIDTH) + string("rgb8")
    body += struct.pack("<B", 0)
    body = pad(body, 4) + struct.pack("<II", WIDTH * 3, len(data)) + data
    return b"\x00\x01\x00\x00" + body


def camera_info(t_ns):
    fx = WIDTH / (2 * math.tan(math.radians(60) / 2))
    cx, cy = WIDTH / 2, HEIGHT / 2
    body = pad(header(t_ns, "camera"), 4)
    body += struct.pack("<II", HEIGHT, WIDTH) + string("plumb_bob")
    body = pad(body, 4) + struct.pack("<I", 5)
    body = pad(body, 8) + struct.pack("<5d", 0, 0, 0, 0, 0)
    body += struct.pack("<9d", fx, 0, cx, 0, fx, cy, 0, 0, 1)
    body += struct.pack("<9d", 1, 0, 0, 0, 1, 0, 0, 0, 1)
    body += struct.pack("<12d", fx, 0, cx, 0, 0, fx, cy, 0, 0, 0, 1, 0)
    body += struct.pack("<IIIIIIB", 0, 0, 0, 0, 0, 0, 0)
    return b"\x00\x01\x00\x00" + body


def main(path):
    with open(path, "wb") as f:
        w = Writer(f, compression=CompressionType.ZSTD, chunk_size=1 << 20)
        w.start(profile="", library="disrupt end-to-end tests")
        image_schema = w.register_schema(
            "sensor_msgs/msg/Image", "ros2msg", IMAGE.encode()
        )
        info_schema = w.register_schema(
            "sensor_msgs/msg/CameraInfo", "ros2msg", CAMERA_INFO.encode()
        )
        pictures = w.register_channel("/camera/image", "cdr", image_schema)
        infos = w.register_channel("/camera/camera_info", "cdr", info_schema)
        for i in range(LENGTH_S * 10 + 1):
            t = START_NS + i * 100_000_000
            w.add_message(infos, log_time=t, publish_time=t, data=camera_info(t))
            w.add_message(pictures, log_time=t, publish_time=t, data=image(t))
        w.finish()


if __name__ == "__main__":
    main(sys.argv[1])

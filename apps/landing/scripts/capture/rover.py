"""A rover for the landing page's captures, on the Foxglove SDK: the topics a small
ground robot publishes (its log, GNSS fixes, transforms, battery, wheel speeds and mode),
written to an MCAP file or served live over the Foxglove WebSocket protocol, as
foxglove_bridge serves a ROS robot. The app is then pointed at it and filmed; nothing
here draws anything.

The rover drives a rounded rectangle 60 m by 30 m at 2.5 m/s, its log saying what a
planner, a localiser, a motor driver and a camera say. Each minute it loses its GNSS
fix for 3.6 s and its left wheel draws too much current for 5 s; a recording marks
both, and a replan, as events.

Usage:
  uv run --with foxglove-sdk==0.32.2 python -I rover.py mcap out.mcap [seconds [lead]]
  uv run --with foxglove-sdk==0.32.2 python -I rover.py serve [port]
"""

import json
import math
import sys
import time

import foxglove
from foxglove.channels import FrameTransformChannel, LocationFixChannel, LogChannel
from foxglove.messages import (
    FrameTransform,
    LocationFix,
    Log,
    LogLevel,
    Quaternion,
    Timestamp,
    Vector3,
)

# The south-west corner of the loop, in Stanford's Main Quad.
ORIGIN = (37.42715, -122.17085)
WIDTH, HEIGHT, RADIUS = 60.0, 30.0, 8.0
SPEED = 2.5
START_NS = 1_796_000_000_000_000_000
METRES_PER_DEGREE = 111_320.0


def loop_point(s):
    """Where the rover is, and which way it heads, s metres round the loop."""
    straight_x, straight_y = WIDTH - 2 * RADIUS, HEIGHT - 2 * RADIUS
    arc = math.pi * RADIUS / 2
    legs = [
        ("line", (RADIUS, 0), 0.0, straight_x),
        ("arc", (WIDTH - RADIUS, RADIUS), -math.pi / 2, arc),
        ("line", (WIDTH, RADIUS), math.pi / 2, straight_y),
        ("arc", (WIDTH - RADIUS, HEIGHT - RADIUS), 0.0, arc),
        ("line", (WIDTH - RADIUS, HEIGHT), math.pi, straight_x),
        ("arc", (RADIUS, HEIGHT - RADIUS), math.pi / 2, arc),
        ("line", (0, HEIGHT - RADIUS), -math.pi / 2, straight_y),
        ("arc", (RADIUS, RADIUS), math.pi, arc),
    ]
    s %= sum(leg[3] for leg in legs)
    for kind, (x, y), angle, length in legs:
        if s > length:
            s -= length
            continue
        if kind == "line":
            return x + s * math.cos(angle), y + s * math.sin(angle), angle
        theta = angle + s / RADIUS
        return (
            x + RADIUS * math.cos(theta),
            y + RADIUS * math.sin(theta),
            theta + math.pi / 2,
        )
    raise AssertionError("past the loop")


def json_channel(topic, name, properties, kw):
    """A JSON topic whose schema has a name, as a ROS or protobuf type would."""
    schema = {"type": "object", "properties": properties}
    return foxglove.Channel(
        topic,
        schema=foxglove.Schema(
            name=name, encoding="jsonschema", data=json.dumps(schema).encode()
        ),
        message_encoding="json",
        **kw,
    )


def stamp(ns):
    return Timestamp(sec=ns // 1_000_000_000, nsec=ns % 1_000_000_000)


LOGS = [
    # (seconds into each minute, level, node, message)
    (2.0, LogLevel.Info, "/planner", "Route loaded: 8 waypoints, 166.3 m"),
    (5.5, LogLevel.Debug, "/camera", "Exposure 8.0 ms, gain 1.4"),
    (9.0, LogLevel.Info, "/planner", "Waypoint 2 reached in 41.2 s"),
    (14.2, LogLevel.Warning, "/localization", "GNSS fix lost: 3 satellites"),
    (17.8, LogLevel.Info, "/localization", "GNSS fix recovered: 12 satellites, HDOP 0.9"),
    (23.4, LogLevel.Warning, "/planner", "Replanning: obstacle 1.8 m ahead"),
    (24.1, LogLevel.Info, "/planner", "New path found, 4.6 m longer"),
    (31.0, LogLevel.Error, "/motor_driver", "Left wheel current 18.2 A over its 15.0 A limit"),
    (31.1, LogLevel.Warning, "/motor_driver", "Speed limited to 0.8 m/s for 5 s"),
    (36.2, LogLevel.Info, "/motor_driver", "Left wheel current back to 6.1 A"),
    (40.5, LogLevel.Debug, "/camera", "Exposure 6.5 ms, gain 1.2"),
    (45.0, LogLevel.Info, "/planner", "Waypoint 3 reached in 36.0 s"),
    (52.7, LogLevel.Warning, "/battery", "Battery at 71 %: 38 min left at this draw"),
    (57.3, LogLevel.Info, "/planner", "Waypoint 4 reached in 12.3 s"),
]


class Rover:
    def __init__(self, context=None):
        kw = {"context": context} if context else {}
        self.log = LogChannel("/rosout", **kw)
        self.fix = LocationFixChannel("/gps/fix", **kw)
        self.tf = FrameTransformChannel("/tf", **kw)
        number = {"type": "number"}
        self.battery = json_channel(
            "/battery",
            "rover.Battery",
            {
                "voltage": number,
                "current": number,
                "percentage": number,
                "cells": {"type": "array", "items": number},
            },
            kw,
        )
        self.wheels = json_channel(
            "/wheels/speed", "rover.WheelSpeeds", {"left": number, "right": number}, kw
        )
        self.mode = json_channel("/mode", "rover.Mode", {"mode": {"type": "string"}}, kw)
        self.logged = set()

    def speed(self, t):
        # Slowed while the motor driver limits it, from 31.1 s to 36.2 s each minute.
        minute = t % 60
        return 0.8 if 31.1 <= minute < 36.2 else SPEED

    def mode_at(self, t):
        minute = t % 60
        if 23.4 <= minute < 24.1:
            return "REPLANNING"
        if 31.1 <= minute < 36.2:
            return "LIMITED"
        return "AUTONOMOUS"

    def step(self, t, ns, travelled):
        """Everything the rover says at t seconds, logged at ns."""
        x, y, heading = loop_point(travelled)
        self.tf.log(
            FrameTransform(
                timestamp=stamp(ns),
                parent_frame_id="map",
                child_frame_id="base_link",
                translation=Vector3(x=x, y=y, z=0.0),
                rotation=Quaternion(
                    x=0.0, y=0.0, z=math.sin(heading / 2), w=math.cos(heading / 2)
                ),
            ),
            log_time=ns,
        )
        tick = round(t * 50)
        # 5 Hz, but for no fix at all while the satellites are lost.
        if tick % 10 == 0 and not 14.2 <= t % 60 < 17.8:
            wobble = 0.4 if 17.8 <= t % 60 < 20.0 else 0.0
            self.fix.log(
                LocationFix(
                    timestamp=stamp(ns),
                    frame_id="gps",
                    latitude=ORIGIN[0] + (y + wobble * math.sin(t * 3)) / METRES_PER_DEGREE,
                    longitude=ORIGIN[1]
                    + (x + wobble * math.cos(t * 2))
                    / (METRES_PER_DEGREE * math.cos(math.radians(ORIGIN[0]))),
                    altitude=12.0,
                ),
                log_time=ns,
            )
        if tick % 5 == 0:  # 10 Hz
            turning = abs(math.sin(heading * 2)) * 0.12
            v = self.speed(t)
            self.wheels.log(
                json.dumps({
                    "left": round(v * (1 - turning) + 0.02 * math.sin(t * 1.3), 4),
                    "right": round(v * (1 + turning) + 0.02 * math.sin(t * 1.1), 4),
                }),
                log_time=ns,
            )
        if tick % 50 == 0:  # 1 Hz
            limited = 31.1 <= t % 60 < 36.2
            self.battery.log(
                json.dumps({
                    "voltage": round(24.6 - t * 0.004 - (0.6 if limited else 0.0), 3),
                    "current": round(18.2 if limited else 6.1 + 0.4 * math.sin(t), 2),
                    "percentage": round(78.0 - t * 0.12, 1),
                    # Six cells in series; the fourth sags most under load.
                    "cells": [
                        round(4.1 - t * 0.0007 - sag * (0.1 if limited else 0.0), 3)
                        for sag in (1.0, 0.9, 1.1, 2.4, 1.0, 0.95)
                    ],
                }),
                log_time=ns,
            )
        if tick % 25 == 0:  # 2 Hz
            self.mode.log(json.dumps({"mode": self.mode_at(t)}), log_time=ns)
        minute, lap = t % 60, int(t // 60)
        for at, level, node, message in LOGS:
            if (lap, at) not in self.logged and minute >= at:
                self.logged.add((lap, at))
                self.log.log(
                    Log(
                        timestamp=stamp(ns),
                        level=level,
                        message=message,
                        name=node,
                        file=f"{node.strip('/')}.cpp",
                        line=100 + int(at * 7) % 300,
                    ),
                    log_time=ns,
                )


EVENTS = [
    # (name, start s, end s, type, what more)
    ("gnss-lost", 14.2, 17.8, "fault", {"node": "/localization"}),
    ("obstacle", 23.4, 24.1, "replan", {"distance_m": "1.8"}),
    ("overcurrent", 31.0, 36.2, "fault", {"wheel": "left", "peak_a": "18.2"}),
]


def write(path, seconds, lead=0.0):
    """`seconds` of the rover from `lead` seconds into its run, as a recording."""
    with foxglove.open_mcap(path, allow_overwrite=True) as mcap:
        rover, travelled = Rover(), 0.0
        for tick in range(round(lead * 50)):
            travelled += rover.speed(tick / 50) / 50
        rover.logged = {(0, at) for at, *_ in LOGS if at < lead}
        for tick in range(int(seconds * 50) + 1):
            t = lead + tick / 50
            rover.step(t, START_NS + tick * 20_000_000, travelled)
            travelled += rover.speed(t) / 50
        # Events as MCAP metadata records, as Foxglove reads them.
        for name, start, end, kind, more in EVENTS:
            if lead <= start and end - lead <= seconds:
                mcap.write_metadata(
                    name,
                    {
                        "start_ns": str(START_NS + round((start - lead) * 1e9)),
                        "end_ns": str(START_NS + round((end - lead) * 1e9)),
                        "type": kind,
                        **more,
                    },
                )


def serve(port):
    server = foxglove.start_server(
        name="rover",
        port=port,
        capabilities=[
            foxglove.Capability.ClientPublish,
            foxglove.Capability.Time,
        ],
        supported_encodings=["json"],
    )
    rover, travelled, start = Rover(), 0.0, time.monotonic()
    try:
        while True:
            t = time.monotonic() - start
            rover.step(t, time.time_ns(), travelled)
            travelled += rover.speed(t) / 50
            server.broadcast_time(time.time_ns())
            time.sleep(max(0.0, start + (round(t * 50) + 1) / 50 - time.monotonic()))
    except KeyboardInterrupt:
        server.stop()


if __name__ == "__main__":
    if sys.argv[1:2] == ["mcap"]:
        write(
            sys.argv[2],
            float(sys.argv[3]) if len(sys.argv) > 3 else 60.0,
            float(sys.argv[4]) if len(sys.argv) > 4 else 0.0,
        )
    elif sys.argv[1:2] == ["serve"]:
        serve(int(sys.argv[2]) if len(sys.argv) > 2 else 8765)
    else:
        sys.exit(__doc__)

"""Publishes the fixtures' messages with rclpy and saves them as a subscriber received them.

Run inside the Jazzy container of `scripts/ros/` by `run.sh`, which puts this folder in the
container's `/tmp`. Each topic `/scene_fixture/<name>` gets a folder `<name>` under the
folder given (inside `/tmp`), holding what `crates/foxglove-ws/examples/capture.rs` would
save from foxglove_bridge: `channel.json`, `schema` (the definition with its dependencies,
put together as foxglove_bridge's `MessageDefinitionCache::get_full_text` does) and
`0.bin`, `1.bin`… (the CDR bytes the middleware delivered to a raw subscription, which
foxglove_bridge forwards unchanged).
"""

import json
import os
import re
import sys
import time
import types

import rclpy
from ament_index_python.packages import get_package_share_directory
from builtin_interfaces.msg import Duration, Time
from geometry_msgs.msg import Point, Point32, Polygon, PolygonStamped, Pose, PoseArray, PoseStamped, Quaternion, Vector3
from nav_msgs.msg import MapMetaData, OccupancyGrid, Path
from rclpy.qos import DurabilityPolicy, HistoryPolicy, QoSProfile, ReliabilityPolicy
from sensor_msgs.msg import LaserScan, PointCloud2, PointField
from std_msgs.msg import ColorRGBA, Header
from visualization_msgs.msg import Marker, MarkerArray

import contents

classes = dict(
    Header=Header, ColorRGBA=ColorRGBA, Point=Point, Point32=Point32, Pose=Pose, Quaternion=Quaternion,
    Vector3=Vector3, PoseStamped=PoseStamped, PoseArray=PoseArray, Polygon=Polygon, PolygonStamped=PolygonStamped,
    LaserScan=LaserScan, PointCloud2=PointCloud2, PointField=PointField, OccupancyGrid=OccupancyGrid,
    MapMetaData=MapMetaData, Path=Path, Marker=Marker, MarkerArray=MarkerArray,
)
try:
    # Built into /tmp by run.sh: the container has no map_msgs.
    from map_msgs.msg import OccupancyGridUpdate

    classes["OccupancyGridUpdate"] = OccupancyGridUpdate
except ImportError:
    print("map_msgs is not built: no grid_update", file=sys.stderr)

# foxglove_bridge's message_definition_cache.cpp, as foxglove-sdk a1f0d77 has it.
FIELD_TYPE = re.compile(r"(?:^|\n)\s*([a-zA-Z0-9_/]+)(?:\[[^\]]*\])?\s+")
PRIMITIVES = {"bool", "byte", "char", "float32", "float64", "int8", "uint8", "int16", "uint16", "int32",
              "uint32", "int64", "uint64", "string"}
DELIMITER = "=" * 80 + "\n"


def msg_text(name):
    package, typename = name.split("/")[0], name.split("/")[-1]
    with open(os.path.join(get_package_share_directory(package), "msg", typename + ".msg")) as f:
        return f.read()


def dependencies(text, package):
    found = set()
    for match in FIELD_TYPE.finditer(text):
        ty = match.group(1)
        if ty in PRIMITIVES:
            continue
        found.add(ty if "/" in ty else f"{package}/{ty}")
    return sorted(found)


def full_text(root):
    seen = set()

    def append(name):
        text = msg_text(name)
        result = text
        for dep in dependencies(text, name.split("/")[0]):
            if dep not in seen:
                seen.add(dep)
                result += "\n" + DELIMITER + "MSG: " + dep + "\n" + append(dep)
        return result

    return append(root)


def type_name(cls):
    module = cls.__module__.split(".")[0]
    return f"{module}/msg/{cls.__name__}"


def capture(node, out, name, cls, messages):
    topic = f"/scene_fixture/{name}"
    received = []
    qos = QoSProfile(history=HistoryPolicy.KEEP_ALL, reliability=ReliabilityPolicy.RELIABLE,
                     durability=DurabilityPolicy.VOLATILE)
    subscription = node.create_subscription(cls, topic, lambda data: received.append(bytes(data)), qos, raw=True)
    publisher = node.create_publisher(cls, topic, qos)
    deadline = time.monotonic() + 10
    while publisher.get_subscription_count() < 1:
        rclpy.spin_once(node, timeout_sec=0.05)
        if time.monotonic() > deadline:
            raise RuntimeError(f"{topic}: no subscriber matched")
    for message in messages:
        publisher.publish(message)
        rclpy.spin_once(node, timeout_sec=0.05)
    deadline = time.monotonic() + 10
    while len(received) < len(messages):
        rclpy.spin_once(node, timeout_sec=0.05)
        if time.monotonic() > deadline:
            raise RuntimeError(f"{topic}: {len(received)} of {len(messages)} arrived")
    node.destroy_publisher(publisher)
    node.destroy_subscription(subscription)

    folder = os.path.join(out, name)
    os.makedirs(folder, exist_ok=True)
    schema_name = type_name(cls)
    with open(os.path.join(folder, "channel.json"), "w") as f:
        f.write(json.dumps({"topic": topic, "encoding": "cdr", "schema_name": schema_name,
                            "schema_encoding": "ros2msg"}, indent=2) + "\n")
    with open(os.path.join(folder, "schema"), "w") as f:
        f.write(full_text(schema_name))
    for i, data in enumerate(received):
        with open(os.path.join(folder, f"{i}.bin"), "wb") as f:
            f.write(data)
    print(f"{name}: {len(received)} messages, {sum(map(len, received))} bytes")


def main():
    out = sys.argv[1]
    if not out.startswith("/tmp/"):
        raise SystemExit("writes only under /tmp")
    rclpy.init()
    node = rclpy.create_node("scene_fixture_capture")
    m = types.SimpleNamespace(**classes)
    stamp = lambda sec, nsec: Time(sec=sec, nanosec=nsec)
    span = lambda sec, nsec: Duration(sec=sec, nanosec=nsec)
    for name, (cls, messages) in contents.messages(m, stamp, span).items():
        capture(node, out, name, cls, messages)
    # The definition foxglove_bridge sent for a pose (crates/decode/fixtures), to check that
    # definitions are put together here as the bridge does.
    with open(os.path.join(out, "PoseStamped.schema"), "w") as f:
        f.write(full_text("geometry_msgs/msg/PoseStamped"))
    # Optionally keep every topic advertised, so `bridge_schemas.mjs` can compare the
    # definitions foxglove_bridge sends for them with those written here.
    if len(sys.argv) > 2:
        publishers = [node.create_publisher(cls, f"/scene_fixture/{name}", 10)
                      for name, (cls, _) in contents.messages(m, stamp, span).items()]
        deadline = time.monotonic() + float(sys.argv[2])
        while time.monotonic() < deadline:
            rclpy.spin_once(node, timeout_sec=0.1)
        for publisher in publishers:
            node.destroy_publisher(publisher)
    node.destroy_node()
    rclpy.shutdown()


if __name__ == "__main__":
    main()

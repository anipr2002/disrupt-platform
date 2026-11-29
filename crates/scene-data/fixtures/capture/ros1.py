"""Publishes the fixtures' messages with rospy and saves them as a subscriber received them.

Run inside the Noetic container of `scripts/ros/` by `run.sh`, which puts this folder in the
container's `/tmp`. Each topic `/scene_fixture/<name>` gets a folder `<name>` under the
folder given (inside `/tmp`): `channel.json`, `schema` (the message class's `_full_text`,
the definition foxglove_bridge on ROS 1 sends) and `0.bin`, `1.bin`… (the bytes a
`rospy.AnyMsg` subscriber received over TCPROS, which the bridge forwards unchanged).
"""

import json
import os
import sys
import time
import types

import rospy
from geometry_msgs.msg import Point, Point32, Polygon, PolygonStamped, Pose, PoseArray, PoseStamped, Quaternion, Vector3
from nav_msgs.msg import MapMetaData, OccupancyGrid, Path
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
# Generated into /tmp by run.sh with genpy: the container has no map_msgs.
sys.path.insert(0, "/tmp/scene-capture/py")
try:
    from map_msgs.msg import OccupancyGridUpdate

    classes["OccupancyGridUpdate"] = OccupancyGridUpdate
except ImportError:
    print("map_msgs is not generated: no grid_update", file=sys.stderr)


def capture(out, name, cls, messages):
    topic = f"/scene_fixture/{name}"
    received = []
    subscriber = rospy.Subscriber(topic, rospy.AnyMsg, lambda message: received.append(bytes(message._buff)))
    publisher = rospy.Publisher(topic, cls, queue_size=len(messages) + 5)
    deadline = time.monotonic() + 10
    while publisher.get_num_connections() < 1:
        time.sleep(0.05)
        if time.monotonic() > deadline:
            raise RuntimeError(f"{topic}: no subscriber connected")
    time.sleep(0.3)
    for message in messages:
        publisher.publish(message)
        time.sleep(0.05)
    deadline = time.monotonic() + 10
    while len(received) < len(messages):
        time.sleep(0.05)
        if time.monotonic() > deadline:
            raise RuntimeError(f"{topic}: {len(received)} of {len(messages)} arrived")
    subscriber.unregister()
    publisher.unregister()

    folder = os.path.join(out, name)
    os.makedirs(folder, exist_ok=True)
    with open(os.path.join(folder, "channel.json"), "w") as f:
        f.write(json.dumps({"topic": topic, "encoding": "ros1", "schema_name": cls._type,
                            "schema_encoding": "ros1msg"}, indent=2) + "\n")
    with open(os.path.join(folder, "schema"), "w") as f:
        f.write(cls._full_text)
    for i, data in enumerate(received):
        with open(os.path.join(folder, f"{i}.bin"), "wb") as f:
            f.write(data)
    print(f"{name}: {len(received)} messages, {sum(map(len, received))} bytes")


def main():
    out = sys.argv[1]
    if not out.startswith("/tmp/"):
        raise SystemExit("writes only under /tmp")
    rospy.init_node("scene_fixture_capture", anonymous=True, disable_signals=True)
    m = types.SimpleNamespace(**classes)
    for name, (cls, messages) in contents.messages(m, rospy.Time, rospy.Duration).items():
        capture(out, name, cls, messages)
    # The definition foxglove_bridge sent for a pose (crates/decode/fixtures), to check that
    # `_full_text` is what the bridge sends.
    with open(os.path.join(out, "PoseStamped.schema"), "w") as f:
        f.write(PoseStamped._full_text)


if __name__ == "__main__":
    main()

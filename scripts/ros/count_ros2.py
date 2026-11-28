"""Ground truth for a stress run on ROS 2: a subscriber in the container, 10,000 deep, that
asks the fixture node for a run and counts what ROS itself delivers, with no bridge in
between. Compare its count with what came through a bridge.

    docker compose -f scripts/ros/compose.yaml exec jazzy bash -c \
      'source /opt/ros/jazzy/setup.bash && python3 /opt/disrupt/count.py 3000 1024 1000'
"""

import struct
import sys
import time

import rclpy
from rclpy.qos import QoSProfile
from std_msgs.msg import String, UInt8MultiArray


def main():
    count, size, rate = (sys.argv[1:4] + ["3000", "1024", "1000"][len(sys.argv) - 1 :])[:3]
    rclpy.init()
    node = rclpy.create_node("ground_truth")
    seen = []
    node.create_subscription(
        UInt8MultiArray,
        "/stress/sequence",
        lambda m: seen.append(struct.unpack("<Q", bytes(m.data[:8]))[0]),
        QoSProfile(depth=10000),
    )
    start = node.create_publisher(String, "/stress/start", 10)
    until = time.monotonic() + 2
    while time.monotonic() < until:
        rclpy.spin_once(node, timeout_sec=0.05)
    start.publish(String(data=f"truth{time.time_ns()} {count} {size} {rate}"))
    until = time.monotonic() + 3 + int(count) / max(float(rate), 500)
    while time.monotonic() < until:
        rclpy.spin_once(node, timeout_sec=0.01)
    print(f"ROS 2, 10,000 deep: received {len(seen)} of {count}, in order: {seen == sorted(seen)}")


if __name__ == "__main__":
    main()

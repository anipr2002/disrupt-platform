"""Ground truth for a stress run on ROS 1: a subscriber in the container, queue 10,000,
that asks the fixture node for a run and counts what ROS itself delivers, with no bridge in
between. Compare its count with what came through the bridge.

    docker compose -f scripts/ros/compose.yaml exec noetic bash -c \
      'source /opt/ros/noetic/setup.bash && python3 /opt/disrupt/count.py 3000 1024 1000'
"""

import struct
import sys
import time

import rospy
from std_msgs.msg import String, UInt8MultiArray


def main():
    count, size, rate = (sys.argv[1:4] + ["3000", "1024", "1000"][len(sys.argv) - 1 :])[:3]
    rospy.init_node("ground_truth")
    seen = []
    rospy.Subscriber(
        "/stress/sequence",
        UInt8MultiArray,
        lambda m: seen.append(struct.unpack("<Q", m.data[:8])[0]),
        queue_size=10000,
    )
    start = rospy.Publisher("/stress/start", String, queue_size=10)
    time.sleep(2)
    start.publish(String(data=f"truth{time.time_ns()} {count} {size} {rate}"))
    time.sleep(3 + int(count) / max(float(rate), 500))
    print(f"ROS 1, queue 10,000: received {len(seen)} of {count}, in order: {seen == sorted(seen)}")


if __name__ == "__main__":
    main()

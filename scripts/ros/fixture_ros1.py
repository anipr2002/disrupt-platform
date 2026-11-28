"""A ROS 1 node whose messages, service and parameter the tests know in advance.

The same as `fixture_ros2.py`, in rospy: `/fixture/greeting` and `/fixture/pose` at
10 Hz with fixed contents, `/fixture/echo_in` repeated on `/fixture/echo_out` with
"echo: " in front, the service `/fixture/set_flag` (std_srvs/SetBool), the
parameter `/fixture/greeting`, and the stress runs on `/stress/start`, `/stress/sequence`
and `/stress/done` described in `fixture_ros2.py`.
"""

import struct
import threading
import time

import rospy
from geometry_msgs.msg import PoseStamped
from std_msgs.msg import String, UInt8MultiArray
from std_srvs.srv import SetBool, SetBoolResponse

GREETING = "hello from ros 1"


class Stress:
    def __init__(self):
        # Deep enough that this node never drops what it publishes; loss is looked for
        # downstream of it.
        self.sequence = rospy.Publisher("/stress/sequence", UInt8MultiArray, queue_size=1000)
        self.done = rospy.Publisher("/stress/done", String, queue_size=10)
        self.last_run = None
        rospy.Subscriber("/stress/start", String, self.on_start)

    def on_start(self, message):
        run, count, size, rate = message.data.split()
        if run == self.last_run:
            return
        self.last_run = run
        threading.Thread(
            target=self.run, args=(run, int(count), int(size), float(rate)), daemon=True
        ).start()

    def run(self, run, count, size, rate):
        # Wait for the bridge's subscription, so what is lost is lost downstream of here.
        deadline = time.monotonic() + 10
        while self.sequence.get_num_connections() == 0 and time.monotonic() < deadline:
            time.sleep(0.05)
        padding = bytes(max(size - 8, 0))
        period = 1.0 / rate if rate > 0 else 0.0
        start = time.monotonic()
        for number in range(1, count + 1):
            if period:
                delay = start + number * period - time.monotonic()
                if delay > 0:
                    time.sleep(delay)
            self.sequence.publish(UInt8MultiArray(data=struct.pack("<Q", number) + padding))
        for _ in range(5):
            self.done.publish(String(data=f"{run} sent {count}"))
            time.sleep(0.5)


def main():
    rospy.init_node("fixture")
    rospy.set_param("/fixture/greeting", "hello")
    Stress()
    greeting = rospy.Publisher("/fixture/greeting", String, queue_size=10)
    pose_publisher = rospy.Publisher("/fixture/pose", PoseStamped, queue_size=10)
    echo = rospy.Publisher("/fixture/echo_out", String, queue_size=10)
    rospy.Subscriber(
        "/fixture/echo_in", String, lambda m: echo.publish(String(data="echo: " + m.data))
    )
    rospy.Service(
        "/fixture/set_flag",
        SetBool,
        lambda r: SetBoolResponse(success=r.data, message="flag on" if r.data else "flag off"),
    )

    pose = PoseStamped()
    pose.header.stamp = rospy.Time(1, 2)
    pose.header.frame_id = "map"
    pose.pose.position.x = 1.0
    pose.pose.position.y = 2.0
    pose.pose.position.z = 3.0
    pose.pose.orientation.w = 1.0

    rate = rospy.Rate(10)
    while not rospy.is_shutdown():
        greeting.publish(String(data=GREETING))
        pose_publisher.publish(pose)
        rate.sleep()


if __name__ == "__main__":
    main()

"""A ROS 2 node whose messages, service and parameter the tests know in advance.

It publishes `/fixture/greeting` (std_msgs/String) and `/fixture/pose`
(geometry_msgs/PoseStamped) at 10 Hz with fixed contents, so the bytes foxglove_bridge
forwards can be checked against what rclpy wrote; repeats whatever arrives on
`/fixture/echo_in` on `/fixture/echo_out` with "echo: " in front, so publishing from a
client can be checked; answers `/fixture/set_flag` (std_srvs/SetBool); and holds the
parameter `greeting`.

For finding loss, `/stress/start` takes "run count size rate_hz" (rate 0: as fast as
possible) and publishes `count` messages on `/stress/sequence` (std_msgs/UInt8MultiArray,
`size` bytes, the first eight the message's number from 1, little-endian), then says
"run sent count" on `/stress/done` five times, half a second apart, so a reader that fell
behind still hears it. A run id it has already seen is ignored, so the command can be
repeated until it is heard.
"""

import struct
import threading
import time

import rclpy
from geometry_msgs.msg import PoseStamped
from rclpy.node import Node
from rclpy.qos import QoSProfile
from std_msgs.msg import String, UInt8MultiArray
from std_srvs.srv import SetBool

GREETING = "hello from ros 2"


class Fixture(Node):
    def __init__(self):
        super().__init__("fixture")
        self.declare_parameter("greeting", "hello")
        self.greeting = self.create_publisher(String, "/fixture/greeting", 10)
        self.pose = self.create_publisher(PoseStamped, "/fixture/pose", 10)
        self.echo = self.create_publisher(String, "/fixture/echo_out", 10)
        self.create_subscription(String, "/fixture/echo_in", self.on_echo, 10)
        self.create_service(SetBool, "/fixture/set_flag", self.on_set_flag)
        self.create_timer(0.1, self.tick)
        # Deep enough that this node never drops what it publishes; loss is looked for
        # downstream of it.
        self.stress = self.create_publisher(
            UInt8MultiArray, "/stress/sequence", QoSProfile(depth=1000)
        )
        self.stress_done = self.create_publisher(String, "/stress/done", 10)
        self.create_subscription(String, "/stress/start", self.on_stress, 10)
        self.last_run = None

    def tick(self):
        self.greeting.publish(String(data=GREETING))
        pose = PoseStamped()
        pose.header.stamp.sec = 1
        pose.header.stamp.nanosec = 2
        pose.header.frame_id = "map"
        pose.pose.position.x = 1.0
        pose.pose.position.y = 2.0
        pose.pose.position.z = 3.0
        pose.pose.orientation.w = 1.0
        self.pose.publish(pose)

    def on_echo(self, message):
        self.echo.publish(String(data="echo: " + message.data))

    def on_set_flag(self, request, response):
        response.success = request.data
        response.message = "flag on" if request.data else "flag off"
        return response

    def on_stress(self, message):
        run, count, size, rate = message.data.split()
        if run == self.last_run:
            return
        self.last_run = run
        threading.Thread(
            target=self.run_stress, args=(run, int(count), int(size), float(rate)), daemon=True
        ).start()

    def run_stress(self, run, count, size, rate):
        # A message published before a subscriber is matched is never delivered to it, so
        # wait for the bridge's subscription; what is lost after that is the bridge's.
        deadline = time.monotonic() + 10
        while self.stress.get_subscription_count() == 0 and time.monotonic() < deadline:
            time.sleep(0.05)
        padding = bytes(max(size - 8, 0))
        period = 1.0 / rate if rate > 0 else 0.0
        start = time.monotonic()
        for number in range(1, count + 1):
            if period:
                delay = start + number * period - time.monotonic()
                if delay > 0:
                    time.sleep(delay)
            self.stress.publish(UInt8MultiArray(data=struct.pack("<Q", number) + padding))
        for _ in range(5):
            self.stress_done.publish(String(data=f"{run} sent {count}"))
            time.sleep(0.5)


def main():
    rclpy.init()
    rclpy.spin(Fixture())


if __name__ == "__main__":
    main()

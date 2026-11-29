"""Moves disrupt_robot (disrupt_robot/urdf/disrupt_robot.urdf) by the clock, so a test can
work out where every link is at any time from the stamp alone.

Publishes, at 30 Hz, stamped with the time t (seconds) it computed from:
- /joint_states: left_wheel_joint and right_wheel_joint 2t rad; turret_joint
  1.5 sin(0.5t); arm_joint 0.5 + 0.8 sin(0.7t); slider_joint 0.05 + 0.05 sin(1.1t) m.
  finger_joint is not published: robot_state_publisher moves it as arm_joint's mimic,
  -arm_joint + 0.2.
- /tf odom -> base_footprint: driving round a circle of 1 m at 0.2 rad/s, at
  (cos 0.2t, sin 0.2t, 0) facing along it (yaw 0.2t + pi/2).
- /tf_static map -> odom: the identity, once.
robot_state_publisher, beside it, publishes /robot_description, the fixed joints on
/tf_static and the moving ones on /tf.
"""

import math

import rclpy
from geometry_msgs.msg import TransformStamped
from rclpy.node import Node
from sensor_msgs.msg import JointState
from tf2_ros import StaticTransformBroadcaster, TransformBroadcaster


def positions(t):
    return {
        "left_wheel_joint": 2.0 * t,
        "right_wheel_joint": 2.0 * t,
        "turret_joint": 1.5 * math.sin(0.5 * t),
        "arm_joint": 0.5 + 0.8 * math.sin(0.7 * t),
        "slider_joint": 0.05 + 0.05 * math.sin(1.1 * t),
    }


class Robot(Node):
    def __init__(self):
        super().__init__("disrupt_robot_motion")
        self.joints = self.create_publisher(JointState, "/joint_states", 10)
        self.tf = TransformBroadcaster(self)
        self.static = StaticTransformBroadcaster(self)
        world = TransformStamped()
        world.header.stamp = self.get_clock().now().to_msg()
        world.header.frame_id = "map"
        world.child_frame_id = "odom"
        world.transform.rotation.w = 1.0
        self.static.sendTransform(world)
        self.create_timer(1.0 / 30.0, self.tick)

    def tick(self):
        stamp = self.get_clock().now().to_msg()
        t = stamp.sec + stamp.nanosec * 1e-9
        state = JointState()
        state.header.stamp = stamp
        for name, position in positions(t).items():
            state.name.append(name)
            state.position.append(position)
        self.joints.publish(state)

        drive = TransformStamped()
        drive.header.stamp = stamp
        drive.header.frame_id = "odom"
        drive.child_frame_id = "base_footprint"
        drive.transform.translation.x = math.cos(0.2 * t)
        drive.transform.translation.y = math.sin(0.2 * t)
        yaw = 0.2 * t + math.pi / 2
        drive.transform.rotation.z = math.sin(yaw / 2)
        drive.transform.rotation.w = math.cos(yaw / 2)
        self.tf.sendTransform(drive)


def main():
    rclpy.init()
    rclpy.spin(Robot())


if __name__ == "__main__":
    main()

# ROS 2 Jazzy with disrupt_robot: robot_state_publisher, its joints moved by the clock
# (robot_ros2.py), and foxglove_bridge on 8765 serving its mesh through assets. A service
# of its own, on a ROS domain of its own, so nothing the other services publish changes.
# Built by compose.yaml in this folder; see README.md.
FROM ros:jazzy-ros-base
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ros-jazzy-foxglove-bridge \
 && rm -rf /var/lib/apt/lists/*
# An ament prefix holding only disrupt_robot, so package://disrupt_robot/… resolves.
COPY disrupt_robot /opt/disrupt/robot_ws/share/disrupt_robot
RUN mkdir -p /opt/disrupt/robot_ws/share/ament_index/resource_index/packages \
 && touch /opt/disrupt/robot_ws/share/ament_index/resource_index/packages/disrupt_robot
COPY robot_ros2.py /opt/disrupt/robot.py
COPY --chmod=755 robot-start.sh /opt/disrupt/start.sh
EXPOSE 8765
CMD ["/opt/disrupt/start.sh"]

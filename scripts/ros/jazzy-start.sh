#!/bin/bash
# Starts the fixture node and rosbridge, then foxglove_bridge in the foreground, so the
# container lives as long as the bridge does.
set -e
source /opt/ros/jazzy/setup.bash
python3 /opt/disrupt/fixture.py &
ros2 launch rosbridge_server rosbridge_websocket_launch.xml port:=9090 > /tmp/rosbridge.log 2>&1 &
# A second bridge that keeps 1,000 messages per topic. The installed one sizes each ROS
# subscription from the depth publishers announce, which DDS does not announce, so it keeps
# one, and a burst is lost (docs/learnings.md, 2026-11-28).
ros2 run foxglove_bridge foxglove_bridge --ros-args -r __node:=foxglove_bridge_deep \
  -p port:=8766 -p min_qos_depth:=1000 -p max_qos_depth:=1000 > /tmp/bridge-deep.log 2>&1 &
exec ros2 run foxglove_bridge foxglove_bridge --ros-args -p port:=8765

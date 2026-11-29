#!/bin/bash
# Starts robot_state_publisher with disrupt_robot's URDF and the node moving its joints,
# then foxglove_bridge in the foreground, so the container lives as long as the bridge does.
set -e
source /opt/ros/jazzy/setup.bash
export AMENT_PREFIX_PATH=/opt/disrupt/robot_ws:$AMENT_PREFIX_PATH
# The URDF goes in as a parameters file: on the command line its text would be read as YAML.
python3 - > /tmp/robot_state_publisher.yaml <<'PY'
import yaml
text = open("/opt/disrupt/robot_ws/share/disrupt_robot/urdf/disrupt_robot.urdf").read()
print(yaml.safe_dump({"robot_state_publisher": {"ros__parameters": {"robot_description": text}}}))
PY
ros2 run robot_state_publisher robot_state_publisher --ros-args \
  --params-file /tmp/robot_state_publisher.yaml > /tmp/robot_state_publisher.log 2>&1 &
python3 /opt/disrupt/robot.py > /tmp/robot.log 2>&1 &
exec ros2 run foxglove_bridge foxglove_bridge --ros-args -p port:=8765

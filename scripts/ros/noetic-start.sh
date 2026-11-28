#!/bin/bash
# Starts a ROS master and the fixture node, then foxglove_bridge in the foreground, so the
# container lives as long as the bridge does.
set -e
source /opt/ros/noetic/setup.bash
roscore > /tmp/roscore.log 2>&1 &
until rostopic list > /dev/null 2>&1; do sleep 0.2; done
python3 /opt/disrupt/fixture.py &
exec roslaunch foxglove_bridge foxglove_bridge.launch port:=8765

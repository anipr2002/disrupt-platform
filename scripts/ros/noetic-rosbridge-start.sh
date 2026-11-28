#!/bin/bash
# Waits for the master in the `noetic` container, then runs rosbridge (with rosapi) in the
# foreground, so the container lives as long as rosbridge does. ROS_MASTER_URI and
# ROS_HOSTNAME come from compose.yaml.
#
# It listens on 19091, the port clients use, because rosbridge on ROS 1 (Autobahn) refuses
# a handshake whose Host header names any other port: forwarded from 19091 to 9090 it
# answered HTTP 400. Its other way out, websocket_external_port, would leave clients inside
# the compose network refused instead.
set -e
source /opt/ros/noetic/setup.bash
until rostopic list > /dev/null 2>&1; do sleep 0.2; done
exec roslaunch rosbridge_server rosbridge_websocket.launch port:=19091
